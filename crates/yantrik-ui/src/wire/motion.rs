//! The person's reduce-motion choice (#1724, from #1623), on both sides of the glass.
//!
//! One file holds it: `$XDG_STATE_HOME/yantrik/motion-reduced`, one word, `yes` or `no`. The shell
//! and the compositor both read that file, so they cannot disagree:
//!
//!   * the shell sets `MotionPrefs.reduced`, which the kit's `Motion` global turns into level
//!     `"none"` (every duration 0 except the short `leave` fade);
//!   * labwc's patch reads the same file when a transition starts (at most once a second) and
//!     again at `labwc --reconfigure`, and runs every transition as `fade` at most. The line in
//!     rc.xml, `<yantrikMotion reduced="yes"/>`, is root's and stays the machine-wide switch; the
//!     file is the person's, so either one reduces motion.
//!
//! Choosing writes the file, then asks labwc to look again, on a worker: no process runs on the UI
//! thread, and a machine with no labwc is a log line.

use std::path::{Path, PathBuf};
use std::time::Duration;

use slint::ComponentHandle;

use crate::{App, MotionPrefs};

/// The file both programs read.
pub fn state_path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("yantrik").join("motion-reduced")
}

/// What the file says. Anything but a first word of `yes` (any case) is "not reduced", exactly as
/// labwc reads it; a missing file is the default, motion on.
pub fn parse(text: &str) -> bool {
    text.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("yes"))
}

pub fn render(reduced: bool) -> &'static str {
    if reduced {
        "yes\n"
    } else {
        "no\n"
    }
}

/// The person's choice now.
pub fn read(path: &Path) -> bool {
    std::fs::read_to_string(path).map(|t| parse(&t)).unwrap_or(false)
}

/// Writes the choice; true when it changed what the file said, so an unchanged choice does not
/// make the compositor reload for nothing.
pub fn write(path: &Path, reduced: bool) -> std::io::Result<bool> {
    if path.exists() && read(path) == reduced {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, render(reduced))?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

/// The one-word file beside it that asks labwc for less: `$XDG_STATE_HOME/yantrik/motion-request`.
/// labwc reads it with the reduced file and never goes above the tier it names (the person's
/// rc.xml tier, the governor and reduce motion still apply under it).
pub fn request_path() -> PathBuf {
    state_path().with_file_name("motion-request")
}

/// What the compositor is asked for, from the renderer and what one full repaint of the shell costs
/// (ms, measured; `render_backend` documents about 96 on the CPU renderer of the slowest VM).
/// Only a CPU renderer that repaints that slowly asks for `off`, which makes map, focus and box
/// changes cuts. Nothing else is ever requested here: a GPU renderer, an unmeasured one and a
/// quick CPU one leave the tier to labwc, whose pixman default is `plain` (it still moves a
/// picture). Never a higher tier than labwc would choose: the request only lowers.
pub fn requested_tier(cpu_renderer: bool, repaint_ms: Option<u64>) -> Option<&'static str> {
    (cpu_renderer && repaint_ms.is_some_and(|ms| ms >= SLOWEST_REPAINT_MS)).then_some("off")
}

/// One full-window software repaint at or above this (ms) is the slowest machine.
pub const SLOWEST_REPAINT_MS: u64 = 96;

/// Writes (`Some`) or removes (`None`) the request; true when the file changed.
pub fn write_request(path: &Path, tier: Option<&str>) -> std::io::Result<bool> {
    let current = std::fs::read_to_string(path).ok().map(|t| t.trim().to_string());
    if current.as_deref() == tier {
        return Ok(false);
    }
    match tier {
        Some(word) => {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, format!("{word}\n"))?;
            std::fs::rename(&tmp, path)?;
        }
        None => {
            if let Err(e) = std::fs::remove_file(path) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(e);
                }
            }
        }
    }
    Ok(true)
}

/// Start of the shell: the saved choice onto `MotionPrefs.reduced`, and, when this machine's
/// repaint cost is known (`YANTRIK_MOTION_REPAINT_MS`, set on the test VM; there is no measuring
/// governor in the shell yet), the tier it asks labwc for. UI thread: one small read, the rest on
/// a worker.
pub fn wire(ui: &App, cpu_renderer: bool) {
    let reduced = read(&state_path());
    ui.global::<MotionPrefs>().set_reduced(reduced);
    tracing::info!(reduced, "Reduce motion read");
    let repaint_ms = std::env::var("YANTRIK_MOTION_REPAINT_MS").ok().and_then(|v| v.trim().parse::<u64>().ok());
    if repaint_ms.is_some() {
        let tier = requested_tier(cpu_renderer, repaint_ms);
        std::thread::spawn(move || match write_request(&request_path(), tier) {
            Ok(true) => {
                tracing::info!(?tier, "Asked labwc for a lower motion tier");
                if let Err(e) = reconfigure() {
                    tracing::info!(error = %e, "labwc was not told; the request applies within a second of the next transition");
                }
            }
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e, "Could not write the motion request"),
        });
    }
}

/// The person chose. The kit follows at once; the file and labwc follow on a worker.
pub fn set_reduced(ui: &App, reduced: bool) {
    ui.global::<MotionPrefs>().set_reduced(reduced);
    std::thread::spawn(move || apply_to_machine(&state_path(), reduced));
}

/// Blocking (a file, then one program with a timeout): worker only.
pub fn apply_to_machine(path: &Path, reduced: bool) {
    match write(path, reduced) {
        Ok(true) => {
            if let Err(e) = reconfigure() {
                tracing::info!(error = %e, "labwc was not told about reduce motion; it applies at the next start");
            }
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "Reduce motion could not be saved"),
    }
}

fn reconfigure() -> Result<(), String> {
    let mut child = std::process::Command::new("labwc")
        .arg("--reconfigure")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("labwc: {e}"))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(format!("labwc exited {s}")),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("labwc did not answer in 3s".into());
            }
            Err(e) => return Err(format!("labwc: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_read_the_way_labwc_reads_it() {
        assert!(parse("yes\n"));
        assert!(parse("YES"));
        assert!(parse("  yes extra"));
        assert!(!parse("no\n"));
        assert!(!parse(""));
        assert!(!parse("yess"));
        assert!(!parse("true"));
    }

    #[test]
    fn only_the_slowest_cpu_machine_asks_for_off() {
        assert_eq!(requested_tier(true, Some(96)), Some("off"));
        assert_eq!(requested_tier(true, Some(400)), Some("off"));
        assert_eq!(requested_tier(true, Some(95)), None, "a quicker CPU machine keeps labwc's own choice");
        assert_eq!(requested_tier(true, None), None, "unmeasured: nothing is asked");
        assert_eq!(requested_tier(false, Some(500)), None, "a GPU renderer is never asked to do less");
    }

    #[test]
    fn the_request_is_written_changed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("y").join("motion-request");
        assert!(!write_request(&path, None).unwrap(), "nothing to remove");
        assert!(write_request(&path, Some("off")).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "off\n");
        assert!(!write_request(&path, Some("off")).unwrap(), "the same request again changes nothing");
        assert!(write_request(&path, None).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn what_is_written_reads_back_and_an_unchanged_choice_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yantrik").join("motion-reduced");
        assert!(!read(&path), "no file: motion stays on");
        assert!(write(&path, true).unwrap());
        assert!(read(&path));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "yes\n");
        assert!(!write(&path, true).unwrap(), "the same choice again: no reconfigure");
        assert!(write(&path, false).unwrap());
        assert!(!read(&path));
        assert!(!write(&path, false).unwrap());
    }
}
