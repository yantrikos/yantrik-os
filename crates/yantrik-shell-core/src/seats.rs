//! Which apps the shell has launched, and whose windows they show: the account `describe shell`'s
//! `windows`, the dock's running marks and `launcher.running` are read from.
//!
//! One record per app id, keyed to the pid that owns the window. Our apps are single-instance: a
//! second copy started while one is open asks the first to show itself and exits, so a live
//! record is never taken over by a second copy, and that copy's exit never removes it.
//!
//! An app of the framework (`crate::framework`) may be running with no window at all: an agent's
//! act or describe starts its instance on demand, and the person's window comes later or never
//! (#978 step 1). So a launch pid cannot say whether the person has a window open. For such an
//! app the instance's own report decides (`yantrik_ipc_contracts::mind_view::window_owners`):
//! - the person's record lists the app only while the report has a window of the person's open;
//! - when the launch that holds the record exits while the instance still has the person's window
//!   open, the record moves to the instance rather than going.
//!
//! Every other program keeps the launch-pid account, less what is drawing in Mind View. An app of
//! the framework with no report yet (it is still starting, or it is an older build) keeps it too.

use std::collections::{HashMap, HashSet};

use yantrik_ipc_contracts::mind_view::window_owners::Report;

use crate::framework;

/// One app the shell launched and has not yet reaped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The logical id the shell launched it under, e.g. `notes`.
    pub app_id: String,
    pub pid: u32,
    /// The binary that was spawned, e.g. `yantrik-notes` or `chromium`.
    pub binary: String,
    /// Unix seconds when it was launched.
    pub since_unix: u64,
}

/// The first number a Mind's window has: 1 is the person's.
pub const FIRST_INSTANCE: u32 = 2;

/// The number in a Mind's window spelling, as `terminal#2` and `terminal.i2` both carry it: ASCII
/// digits only, no sign, no leading zero, `2..=9999`. The one rule everywhere a window is named.
pub fn window_number(digits: &str) -> Option<u32> {
    if digits.is_empty() || digits.len() > 4 || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (FIRST_INSTANCE..=9999).contains(&n).then_some(n)
}

/// The number of the Mind-window instance `app_id` (`<framework_id>.i<N>`), or `None`.
pub fn instance_number(app_id: &str, framework_id: &str) -> Option<u32> {
    window_number(app_id.strip_prefix(framework_id)?.strip_prefix(".i")?)
}

/// Whether `app_id` names a mind's own instance of one of our apps ("terminal.i2").
pub fn is_instance(app_id: &str) -> bool {
    app_id.rsplit_once(".i").is_some_and(|(app, n)| framework::by_id(app).is_some() && window_number(n).is_some())
}

/// The shell's account of what it launched.
#[derive(Debug, Default)]
pub struct Seats {
    apps: HashMap<String, Record>,
}

impl Seats {
    /// The shell started `record`. Says whether the record is now this pid's.
    pub fn launched(&mut self, record: Record, alive: impl Fn(u32) -> bool) -> bool {
        if let Some(open) = self.apps.get(&record.app_id) {
            if open.pid != record.pid && alive(open.pid) {
                return false;
            }
        }
        self.apps.insert(record.app_id.clone(), record);
        true
    }

    /// The process `pid`, launched as `app_id`, has exited. `report` is an app of the framework's
    /// own report of its windows, by its program.
    pub fn exited(&mut self, app_id: &str, pid: u32, report: impl Fn(&str) -> Option<Report>, alive: impl Fn(u32) -> bool) {
        let Some(open) = self.apps.get_mut(app_id).filter(|open| open.pid == pid) else { return };
        // A Mind's window (`<framework id>.i<N>`) is its own child's and ends with it; every other
        // id (the person's launch, under whatever id the dock gives it) may hand over.
        let minds_window = framework::by_program(&open.binary).is_some_and(|a| instance_number(app_id, a.id).is_some());
        let instance = (!minds_window)
            .then(|| report(&open.binary))
            .flatten()
            .filter(|r| r.person > 0 && r.pid != pid && alive(r.pid));
        match instance {
            // A second copy handed the person's launch over and left: the window is the instance's.
            Some(r) => open.pid = r.pid,
            None => {
                self.apps.remove(app_id);
            }
        }
    }

    /// Every record whose process is alive, by id.
    pub fn records(&self, alive: impl Fn(u32) -> bool) -> Vec<Record> {
        let mut apps: Vec<Record> = self.apps.values().filter(|a| alive(a.pid)).cloned().collect();
        apps.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        apps
    }

    /// The apps with a window on the person's desktop. An app of the framework that reports its
    /// windows is listed while it has one of the person's; every other live record is listed
    /// unless it is drawing in Mind View (`in_mind_view`, the pids launched there).
    pub fn persons(
        &self,
        in_mind_view: &HashSet<u32>,
        alive: impl Fn(u32) -> bool,
        report: impl Fn(&str) -> Option<Report>,
    ) -> Vec<Record> {
        let mut out = self.records(alive);
        out.retain(|a| {
            // Drawn in Mind View's compositor: named there and nowhere else, whatever any report says.
            if in_mind_view.contains(&a.pid) {
                return false;
            }
            let app = framework::by_program(&a.binary);
            // The report is the default instance's. A numbered instance (`terminal.i3`) is its own
            // process, on the desktop since Mind View does not have it: the launch pid's account.
            if app.is_some_and(|f| instance_number(&a.app_id, f.id).is_some()) {
                return true;
            }
            app.and(report(&a.binary)).is_none_or(|r| r.person > 0)
        });
        out
    }
}

/// Whether a launch record may be listed once the desktop's compositor has been asked. The
/// compositor gives no process for a window, so windows are matched to records by program: a
/// numbered instance (`is_instance`) is listed only when there are as many `windows` of its program
/// as `records`. One window more is one the shell has no record of (it started again meanwhile). Otherwise it cannot be told which window is whose, the
/// window is the person's, and the instance is not listed: never a tile that stands for nothing.
/// The person's own launch is listed before its window maps.
pub fn instance_listed(is_instance: bool, windows: usize, records: usize) -> bool {
    !is_instance || (records > 0 && windows == records)
}

/// The report the instance of the framework app `app` (default profile) keeps in `dir`, the
/// session's socket directory: a file of this account's, small, and naming a live process. Anything
/// else is no report, and the shell falls back to the launch pids.
pub fn read_report(dir: &std::path::Path, app: &framework::FrameworkApp, alive: impl Fn(u32) -> bool) -> Option<Report> {
    read_report_with(dir, app, alive, exe_of)
}

/// The program process `pid` runs, by the path `/proc/<pid>/exe` links to.
pub fn exe_of(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok().and_then(|p| p.to_str().map(str::to_string))
}

/// [`read_report`] with the way to ask which program a pid runs given.
///
/// A report counts only when the process it names runs the app's own program: any process of this
/// account can write a file, and a pid outlives its process when the system reuses it, so a stale or
/// forged report would add the app to the person's windows or hide it. Where there is no way to ask
/// (off Linux) the report stands as written.
pub fn read_report_with(
    dir: &std::path::Path,
    app: &framework::FrameworkApp,
    alive: impl Fn(u32) -> bool,
    exe_of: impl Fn(u32) -> Option<String>,
) -> Option<Report> {
    use yantrik_ipc_contracts::mind_view::window_owners::{file_name, MAX_BYTES};
    let path = dir.join(file_name(app.id));
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() as usize > MAX_BYTES || !ours(&meta) {
        return None;
    }
    let report = Report::parse(&std::fs::read_to_string(&path).ok()?)?;
    if !alive(report.pid) {
        return None;
    }
    if cfg!(target_os = "linux") {
        let exe = exe_of(report.pid)?;
        let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
        if std::path::Path::new(exe).file_name().and_then(|n| n.to_str()) != Some(app.program) {
            return None;
        }
    }
    Some(report)
}

#[cfg(unix)]
fn ours(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid cannot fail and touches no memory.
    meta.uid() == unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn ours(_meta: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
#[path = "seats_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "seats_displays_tests.rs"]
mod displays_tests;
