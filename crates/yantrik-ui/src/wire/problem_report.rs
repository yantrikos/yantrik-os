//! Report a problem: the records this desktop wrote when something went wrong, and the one act
//! that sends one of them anywhere.
//!
//! The records are written by `yantrik_app_runtime::problems` — by an app's own panic hook, or by
//! the launcher's reaper when a child dies badly. This module reads them, shows one in full, and
//! sends it only when the person presses Send (or a mind calls `report_problem`, which is graded
//! `sensitive` and so raises a card). The intake it sends to holds the project's GitHub token;
//! nothing on this machine does. See `design/problem-reports-2026-09-23.md`.

use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use yantrik_app_runtime::problems::{self, Problem};

use crate::app_context::AppContext;
use crate::{App, ProblemRow};

/// Where a report goes. The service creates or updates one GitHub issue per crash signature and
/// answers with where it landed. It records the sender's address for its rate limiter only, and
/// puts nothing about the sender in the issue.
pub const INTAKE_URL: &str = "https://report.yantrikos.com/v1/report";

/// How often the desktop looks for a record it has not seen, to say so once.
const POLL: Duration = Duration::from_secs(30);

pub fn wire(ui: &App, _ctx: &AppContext) {
    let weak = ui.as_weak();
    refresh(&weak);

    let w = weak.clone();
    ui.on_problem_refresh(move || refresh(&w));

    let w = weak.clone();
    ui.on_problem_select(move |index| {
        let Some(ui) = w.upgrade() else { return };
        ui.set_problem_selected(index);
        ui.set_problem_status("".into());
        match nth(index) {
            Some((_, problem)) => {
                let json = serde_json::to_string_pretty(&problem).unwrap_or_default();
                ui.set_problem_json(json.into());
            }
            None => ui.set_problem_json("".into()),
        }
    });

    let w = weak.clone();
    ui.on_problem_delete(move || {
        let Some(ui) = w.upgrade() else { return };
        if let Some((path, _)) = nth(ui.get_problem_selected()) {
            let _ = std::fs::remove_file(&path);
            tracing::info!(path = %path.display(), "Problem record deleted by the person");
        }
        ui.set_problem_selected(-1);
        ui.set_problem_json("".into());
        refresh(&w);
    });

    let w = weak.clone();
    ui.on_problem_send(move || {
        let Some(ui) = w.upgrade() else { return };
        let Some((path, problem)) = nth(ui.get_problem_selected()) else {
            ui.set_problem_status("Pick a record first.".into());
            return;
        };
        let note = ui.get_problem_note().to_string();
        send_from_ui(&ui, path, problem, note);
    });

    // Say so, once, when a record appears that the desktop has not mentioned. The record is on
    // disk either way; the toast is only so the person knows there is something to look at.
    let w = weak.clone();
    let mut seen: Option<PathBuf> = newest().map(|(p, _)| p);
    let mut stamp = Looked { stamp: None, read_at: None };
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, POLL, move || {
        crate::timer_census::tick(concat!(file!(), ":", line!()));
        if let Some(failure) = sleep_guard_record() {
            if yantrik_ui_kit::lock_shared::should_show(shown(), failure.when) {
                tell_slept_unlocked(&w, &failure);
            }
        }
        // Read the records only when the directory changed: a record appearing, or going, changes
        // its modification time (#1615). One `stat` at rest.
        if !dir_changed(&mut stamp) {
            return;
        }
        let Some((path, problem)) = newest() else { return };
        if seen.as_ref() == Some(&path) {
            return;
        }
        seen = Some(path);
        let what = match problem.kind.as_str() {
            "panic" | "crash" => format!("{} crashed", problem.program),
            _ => format!("{} reported a failure", problem.program),
        };
        super::toast::local(
            &w,
            "Yantrik",
            &what,
            "It left a record on this machine. Open Problems to read it and decide whether to send it.",
            1,
        );
        refresh(&w);
    });
    // The timer lives as long as the shell; leaking it is the idiom the other wire modules use.
    std::mem::forget(timer);
}

/// The record the sleep guard left, root's, when it could not lock this session (or could not
/// confirm it had) before a sleep (`lock_shared::read_failure`: read only if root owns the file
/// and no one else can write it).
fn sleep_guard_record() -> Option<yantrik_ui_kit::lock_shared::GuardFailure> {
    // SAFETY: getuid takes no arguments and touches no memory.
    yantrik_ui_kit::lock_shared::read_failure(unsafe { libc::getuid() })
}

/// The newest record the person has been told about, kept on disk: a record written while the
/// shell was down (it crashed, the machine slept, the guard failed) is shown once when the shell
/// is back. The file is the person's own and only says what was shown; it cannot make a record.
fn shown_path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("yantrik/sleep-guard-shown")
}

fn shown() -> Option<u64> {
    std::fs::read_to_string(shown_path()).ok()?.trim().parse().ok()
}

fn mark_shown(when: u64) {
    let path = shown_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, when.to_string());
}

/// Say it, once, through the toast and the problem records this module already shows, in the
/// words of what the guard knew.
fn tell_slept_unlocked(ui: &slint::Weak<App>, failure: &yantrik_ui_kit::lock_shared::GuardFailure) {
    use chrono::TimeZone as _;
    let hhmm = chrono::Local
        .timestamp_opt(failure.when as i64, 0)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default();
    let message = yantrik_ui_kit::lock_shared::failure_message(&hhmm, failure.kind, &failure.why);
    tracing::error!(%message, "The sleep guard's report");
    let record = problems::problem("sleep-guard", "yantrik-sleep-guard", &message, None, None);
    let _ = problems::write(&record);
    let title = match failure.kind {
        yantrik_ui_kit::lock_shared::FailureKind::Unlocked => "This machine went to sleep unlocked",
        yantrik_ui_kit::lock_shared::FailureKind::Unconfirmed => "The sleep guard could not confirm the lock",
    };
    super::toast::local(ui, "Yantrik", title, &message, 2);
    mark_shown(failure.when);
    refresh(ui);
}

/// How often the records are read whatever the directory's stamp says. A record written inside the
/// same modification-time tick as the last look, or rewritten in place (which does not change the
/// directory's time), is seen by this slow read. The poll is 30 s, so this is every fourth poll.
const SLOW_REREAD: Duration = Duration::from_secs(120);

/// What the last look at the problems directory saw, and when records were last read.
struct Looked {
    stamp: Option<std::time::SystemTime>,
    read_at: Option<std::time::Instant>,
}

/// Whether to read the records now: the directory's modification time differs from the last look,
/// or [`SLOW_REREAD`] has passed, or it is the first look. One `stat` otherwise.
fn dir_changed(last: &mut Looked) -> bool {
    changed_at(&problems::dir(), last, std::time::Instant::now())
}

fn changed_at(dir: &std::path::Path, last: &mut Looked, now: std::time::Instant) -> bool {
    let stamp = std::fs::metadata(dir).ok().and_then(|m| m.modified().ok());
    let due = last.read_at.is_none_or(|at| now.saturating_duration_since(at) >= SLOW_REREAD);
    if stamp.is_some() && stamp == last.stamp && !due {
        return false;
    }
    last.stamp = stamp;
    last.read_at = Some(now);
    true
}

/// Every record on disk, newest first — the order a person wants.
fn records() -> Vec<(PathBuf, Problem)> {
    let mut all = problems::list();
    all.reverse();
    all
}

fn newest() -> Option<(PathBuf, Problem)> {
    records().into_iter().next()
}

fn nth(index: i32) -> Option<(PathBuf, Problem)> {
    if index < 0 {
        return None;
    }
    records().into_iter().nth(index as usize)
}

/// The record a caller named by file name, or the newest when it named none.
pub(crate) fn pick(name: &str) -> Option<(PathBuf, Problem)> {
    if name.is_empty() {
        return newest();
    }
    records()
        .into_iter()
        .find(|(p, _)| p.file_name().is_some_and(|f| f.to_string_lossy() == name))
}

fn refresh(weak: &slint::Weak<App>) {
    let Some(ui) = weak.upgrade() else { return };
    let rows: Vec<ProblemRow> = records()
        .iter()
        .map(|(path, p)| ProblemRow {
            id: path
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default()
                .into(),
            title: title_of(p).into(),
            when: when_of(p.when).into(),
            kind: p.kind.clone().into(),
        })
        .collect();
    let count = rows.len() as i32;
    ui.set_problem_rows(ModelRc::new(VecModel::from(rows)));
    if ui.get_problem_selected() >= count {
        ui.set_problem_selected(-1);
        ui.set_problem_json("".into());
    }
}

/// "yantrik-studio panicked" — the program and what it did, as a person would say it.
pub(crate) fn title_of(p: &Problem) -> String {
    let verb = match p.kind.as_str() {
        "panic" => "panicked",
        "crash" => "crashed",
        _ => "failed",
    };
    format!("{} {verb}", p.program)
}

/// Local clock time for today, the date otherwise. Unix seconds in, a short string out.
pub(crate) fn when_of(unix: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let age = now.saturating_sub(unix);
    if age < 60 {
        "just now".to_string()
    } else if age < 3600 {
        format!("{} min ago", age / 60)
    } else if age < 86_400 {
        format!("{} h ago", age / 3600)
    } else {
        format!("{} days ago", age / 86_400)
    }
}

/// The one thing that sends: a POST of the record and the note, off the UI thread, with the
/// outcome — where it landed, or why it did not — written back into the screen's status line.
pub(crate) fn send_from_ui(ui: &App, path: PathBuf, problem: Problem, note: String) {
    ui.set_problem_sending(true);
    ui.set_problem_status("Sending…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let outcome = send(&problem, &note);
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_problem_sending(false);
            match outcome {
                Ok(sent) => {
                    tracing::info!(record = %path.display(), issue = %sent.issue_url, "Problem report sent");
                    ui.set_problem_status(SharedString::from(sent.sentence()));
                    ui.set_problem_note("".into());
                }
                Err(why) => {
                    tracing::warn!(record = %path.display(), %why, "Problem report not sent");
                    ui.set_problem_status(
                        format!("Not sent: {why}. The record is still here; try again later.").into(),
                    );
                }
            }
        });
    });
}

/// What the intake answered.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct Sent {
    pub issue_url: String,
    #[serde(default)]
    pub issue_number: u64,
    /// How many reports share this signature, this one included.
    #[serde(default = "one")]
    pub count: u64,
    #[serde(default)]
    pub created: bool,
}

fn one() -> u64 {
    1
}

impl Sent {
    pub fn sentence(&self) -> String {
        if self.created {
            format!("Sent. It opened issue #{} — {}", self.issue_number, self.issue_url)
        } else if self.count > 1 {
            format!(
                "Sent. It joined {} earlier report{} of the same problem on issue #{} — {}",
                self.count - 1,
                if self.count == 2 { "" } else { "s" },
                self.issue_number,
                self.issue_url
            )
        } else {
            format!("Sent — {}", self.issue_url)
        }
    }
}

/// POST the record. The body is the record as the file holds it plus the note; nothing about the
/// machine or the person is added here, and the intake adds nothing either.
fn send(problem: &Problem, note: &str) -> Result<Sent, String> {
    let body = serde_json::json!({ "record": problem, "note": note });
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build();
    let response = agent
        .post(INTAKE_URL)
        .set("Content-Type", "application/json")
        .set("User-Agent", "yantrik-os problem report")
        .send_string(&body.to_string())
        .map_err(|e| match e {
            ureq::Error::Status(code, resp) => {
                let text = resp.into_string().unwrap_or_default();
                format!("the intake answered {code}: {}", text.chars().take(200).collect::<String>())
            }
            ureq::Error::Transport(t) => format!("could not reach report.yantrikos.com ({t})"),
        })?;
    let text = response.into_string().map_err(|e| format!("unreadable answer: {e}"))?;
    serde_json::from_str::<Sent>(&text)
        .map_err(|e| format!("the intake's answer was not understood: {e}"))
}

/// The list `describe shell` carries under `problems`, so a mind can see what went wrong and name
/// a record to `report_problem`.
pub(crate) fn for_describe() -> serde_json::Value {
    let mind = crate::control_files_mind::a_mind_is_calling();
    let rows: Vec<serde_json::Value> = records().iter().take(20).map(|(path, p)| described(&path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), p, mind)).collect();
    serde_json::Value::Array(rows)
}

/// One record as `describe shell` lists it. A message or a program that names a secret (a crash that
/// says `failed to read ~/.kube/config`) is replaced for a mind by a note (#1247, gate 12 audit).
fn described(record: &str, p: &Problem, mind: bool) -> serde_json::Value {
    let message: String = p.message.chars().take(160).collect();
    let hidden = crate::control_window_titles::hides(&message, mind) || crate::control_window_titles::hides(&p.program, mind);
    serde_json::json!({
        "record": record,
        "kind": p.kind,
        "program": if hidden { "a program".to_string() } else { p.program.clone() },
        "message": if hidden { "(not shown: it names a protected file)".to_string() } else { message },
        "message_hidden": hidden,
        "when": p.when,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gate 12 audit: a record whose message names a secret is not shown to a mind, and whole to the person.
    #[test]
    fn a_problem_that_names_a_secret_is_hidden_from_a_mind_only() {
        let mut p = problem("panic", "yantrik-shell");
        p.message = "failed to read /home/ann/.kube/config: denied".into();
        let seen = described("r1", &p, true);
        assert_eq!(seen["message_hidden"], true);
        assert!(!seen.to_string().contains("kube"), "{seen}");
        let own = described("r1", &p, false);
        assert!(own["message"].as_str().is_some_and(|m| m.contains(".kube/config")) && own["message_hidden"] == false);
        let fine = described("r2", &problem("panic", "yantrik-shell"), true);
        assert_eq!((fine["message"].as_str(), fine["message_hidden"].clone()), (Some("m"), serde_json::json!(false)));
    }

    fn problem(kind: &str, program: &str) -> Problem {
        Problem {
            kind: kind.into(),
            program: program.into(),
            version: "v0".into(),
            git: "abc".into(),
            message: "m".into(),
            location: None,
            backtrace: None,
            log_tail: vec![],
            machine: serde_json::json!({}),
            when: 0,
        }
    }

    #[test]
    fn a_record_is_titled_the_way_a_person_would_say_it() {
        assert_eq!(title_of(&problem("panic", "yantrik-studio")), "yantrik-studio panicked");
        assert_eq!(title_of(&problem("crash", "yantrik-arcade")), "yantrik-arcade crashed");
        assert_eq!(title_of(&problem("failure", "yantrik-ui")), "yantrik-ui failed");
    }

    #[test]
    fn the_intakes_answer_becomes_one_honest_sentence() {
        let created = Sent { issue_url: "https://x/1".into(), issue_number: 1, count: 1, created: true };
        assert_eq!(created.sentence(), "Sent. It opened issue #1 — https://x/1");
        let joined = Sent { issue_url: "https://x/1".into(), issue_number: 1, count: 3, created: false };
        assert_eq!(
            joined.sentence(),
            "Sent. It joined 2 earlier reports of the same problem on issue #1 — https://x/1"
        );
        let second = Sent { issue_url: "https://x/1".into(), issue_number: 1, count: 2, created: false };
        assert!(second.sentence().contains("1 earlier report of"), "{}", second.sentence());
    }

    #[test]
    fn ages_read_as_a_person_would_write_them() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(when_of(now), "just now");
        assert_eq!(when_of(now - 300), "5 min ago");
        assert_eq!(when_of(now - 7200), "2 h ago");
        assert_eq!(when_of(now - 3 * 86_400), "3 days ago");
    }
}

#[cfg(test)]
mod dir_stamp_tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn the_directory_is_read_when_its_stamp_changes_and_again_after_the_slow_interval() {
        let d = std::env::temp_dir().join(format!("yantrik-problems-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let t0 = Instant::now();
        let mut last = Looked { stamp: None, read_at: None };
        assert!(changed_at(&d, &mut last, t0), "the first look reads");
        for i in 1..4 {
            assert!(!changed_at(&d, &mut last, t0 + Duration::from_secs(30 * i)), "nothing changed, nothing read");
        }
        assert!(changed_at(&d, &mut last, t0 + SLOW_REREAD), "a record written inside the same tick is seen by the slow read");
        assert!(!changed_at(&d, &mut last, t0 + SLOW_REREAD + Duration::from_secs(30)), "and the slow clock restarts");
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(d.join("a.json"), "{}").unwrap();
        assert!(changed_at(&d, &mut last, t0 + SLOW_REREAD + Duration::from_secs(31)), "a new record is read");
        let _ = std::fs::remove_dir_all(&d);
    }
}
