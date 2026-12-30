//! Installing and starting a harness, as a job whose output the person can watch.
//!
//! One thing the Harnesses page could not do before was change anything. It listed what had
//! attached, and a mind that needed an `npm install` or a unit started was a row that did not
//! exist. So the page grew two buttons, and both are jobs rather than calls: an `npm install -g`
//! takes half a minute on a good connection, and a button that freezes the settings screen for
//! thirty seconds with nothing on it is a button people press twice.
//!
//! # Streamed, because that is the only honest progress
//!
//! There is no way to know how far through `npm install` is. What there is, is what it is saying,
//! so that is what the row shows: the last few lines of the command's own output, updated as they
//! arrive. `crate::harness_catalogue::JobView` is what a row reads, and it says `running` until
//! the process exits — which is why a row mid-install says "Installing…" and not "Not installed".
//!
//! # Run as the person, with the person's own environment
//!
//! `sh -lc`, a login shell, with `~/.local/bin` put first on its PATH: that is where every
//! installer in harnesses/lib/install puts what it installs (Node included), and a shell started
//! from a session manager does not have it. A command that works when the person types it and
//! fails from a button is worse than no button.
//!
//! # What is not here
//!
//! Nothing here writes a config file itself. The model step after an install is
//! `wire::harness_provider::wire_after_install` (the install-time default: the harness's own
//! adapter in `provider_handoff`, its own file kept for Revert). Otherwise "Needs setup" names a path and stops: the file holds an endpoint
//! and the name of a variable holding a key, both of which are the person's to write, and a
//! desktop that offered to fill one in would be a desktop asking for a key it has nowhere to put.
//! Nothing in this module reads one either, so no output it can produce contains one.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

use crate::harness_catalogue::{shell_quote, Install, JobKind, JobView, Manifest, JOB_PATH_PRELUDE, LOG_LINES};

struct Job {
    kind: JobKind,
    doing: String,
    lines: Vec<String>,
    running: bool,
    error: String,
}

impl Job {
    fn view(&self) -> JobView {
        JobView {
            kind: self.kind,
            running: self.running,
            doing: self.doing.clone(),
            log: self.lines.join("\n"),
            error: self.error.clone(),
        }
    }
}

#[derive(Default)]
struct Board {
    jobs: HashMap<String, Job>,
    /// What a row says that no job did ([`say`]). A finished job is forgotten once its harness
    /// attaches ([`clear_settled`]); this stays until it is no longer true.
    notes: HashMap<String, String>,
}

fn board() -> &'static Mutex<Board> {
    static BOARD: OnceLock<Arc<Mutex<Board>>> = OnceLock::new();
    BOARD.get_or_init(|| Arc::new(Mutex::new(Board::default())))
}

fn with_board<T>(f: impl FnOnce(&mut Board) -> T) -> T {
    let mut guard = board().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// What every harness with a job has been doing, for the catalogue to fold into its rows.
pub fn views() -> HashMap<String, JobView> {
    with_board(|board| with_notes(board.jobs.iter().map(|(id, job)| (id.clone(), job.view())).collect(), &board.notes))
}

/// The jobs' views with each note as the error of its harness's row, under a job's own: a job that
/// failed or is running says what it says.
fn with_notes(mut views: HashMap<String, JobView>, notes: &HashMap<String, String>) -> HashMap<String, JobView> {
    for (id, note) in notes {
        let view = views.entry(id.clone()).or_default();
        if !view.running && view.error.is_empty() {
            view.error = note.clone();
        }
    }
    views
}

/// Say on a harness's row why it is not doing what it was set up for, until [`unsay`]: not a job, so
/// that opening Settings → Minds does not clear it with the jobs that finished.
pub fn say(id: &str, why: &str) {
    let changed = with_board(|board| board.notes.insert(id.to_string(), why.to_string()).as_deref() != Some(why));
    if changed {
        tracing::info!(harness = %id, "a row says why");
        crate::harness_catalogue::invalidate();
    }
}

/// The row has nothing more to say about [`say`].
pub fn unsay(id: &str) {
    if with_board(|board| board.notes.remove(id).is_some()) {
        crate::harness_catalogue::invalidate();
    }
}

/// `true` while any job is running, so the refresh can keep polling while something is happening
/// and stay quiet when nothing is.
pub fn busy() -> bool {
    with_board(|board| board.jobs.values().any(|j| j.running))
}

/// `true` while a job this shell started for `id` is running.
pub fn running(id: &str) -> bool {
    with_board(|board| board.jobs.get(id).is_some_and(|j| j.running))
}

/// Say on a harness's row why an install was not started, as a failed install says why it
/// failed: in the row's own sentence, with Install offered again.
///
/// For an install the desktop would have started by itself (`crate::default_mind`), whose
/// reason — no internet, no model picked — exists before any command runs. Never over a job
/// that is running: what that job says is the truth until it ends.
pub fn refuse(id: &str, why: &str) {
    with_board(|board| {
        if board.jobs.get(id).is_some_and(|j| j.running) {
            return;
        }
        board.jobs.insert(
            id.to_string(),
            Job {
                kind: JobKind::Install,
                doing: String::new(),
                lines: Vec::new(),
                running: false,
                error: why.to_string(),
            },
        );
    });
    tracing::info!(harness = %id, "an install was not started");
}

/// Only the Settings button can request a move. Keep the existing model settings.
pub(crate) fn move_hermes() -> Result<String, String> {
    if !crate::turn_source::typed() || !crate::provider_handoff::hermes_needs_move() {
        return Err("Check Hermes in Settings → Minds before moving it.".into());
    }
    let command = system_unit_command("install", "hermes");
    spawn("hermes", JobKind::Install, "Moving Hermes to its own account", command.clone(), None)?;
    Ok(command)
}

/// Run the manifest's install command for `id`.
///
/// Returns the command that was started, so the caller can say what it ran — a person who
/// pressed a button that changes their machine is owed the sentence it ran.
pub fn install(manifest: &Manifest) -> Result<String, String> {
    if manifest.id == "hermes" && crate::provider_handoff::hermes_needs_move() {
        return Err("Move Hermes from Settings → Minds.".into());
    }
    let install: &Install = manifest
        .install
        .as_ref()
        .ok_or_else(|| format!("{} has no install command of its own — read its documentation", manifest.id))?;
    let command = install.command_in(&manifest.dir);
    let doing = if install.doing.is_empty() { command.clone() } else { install.doing.clone() };
    // An install that worked goes straight on to the harness's own setup, where it has one: a
    // Hermes with no model is a Hermes that attaches and cannot answer, and a row that says "run
    // hermes model in a terminal" is a step the person has to find for themselves.
    //
    // The model comes first, with no question (the install-time default): a harness the desktop
    // can wire is pointed at the person's model, and its own model setup is not opened, since the
    // gateway answers it. One that cannot be wired goes on to its own setup, as before.
    let then: Option<Then> = {
        let manifest = manifest.clone();
        Some(Box::new(move || {
            if crate::provider_handoff::adapter_for(&manifest.id).is_some() {
                crate::wire::harness_provider::wire_after_install(&manifest.id);
                // The default Mind takes over the conversation only once it is wired and the gateway
                // would take its call: seen here, after `installed` was written and the model wired.
                crate::default_mind::settle();
                if crate::provider_handoff::uses_gateway(&crate::wire::harness_provider::home_dir(), &manifest.id) {
                    return;
                }
            }
            if manifest.configure.is_some() {
                if let Err(e) = configure(&manifest) {
                    tracing::warn!(harness = %manifest.id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "the setup after an install did not open");
                }
            }
        }) as Then)
    };
    spawn(&manifest.id, JobKind::Install, &doing, command.clone(), then)?;
    Ok(command)
}

/// Open the harness's own setup in a terminal: its model, its sign-in. The person types into it;
/// nothing here reads what they type or what the harness writes.
pub fn configure(manifest: &Manifest) -> Result<String, String> {
    let configure = manifest
        .configure
        .as_ref()
        .ok_or_else(|| format!("{} has no setup of its own to open", manifest.id))?;
    let command = configure.command_in(&manifest.dir);
    let title = if configure.title.is_empty() { configure.label.as_str() } else { configure.title.as_str() };
    crate::terminal_window::open(title, &format!("{JOB_PATH_PRELUDE}{command}"), &[])?;
    tracing::info!(harness = %manifest.id, "opened the harness's own setup");
    Ok(command)
}

/// What to do once a job has finished well.
type Then = Box<dyn FnOnce() + Send>;

/// Enable and start a harness's unit.
///
/// Two steps, and the first one is why this is not simply `systemctl --user enable --now`: the
/// image stages each unit where systemd can see it, but a machine installed before that, or a
/// checkout, has the unit file sitting beside the harness source where systemd will never look.
/// So a unit systemd does not know about is copied into `~/.config/systemd/user` first. That is
/// exactly what each README tells a person to do by hand.
pub fn start(manifest: &Manifest) -> Result<String, String> {
    if manifest.unit.is_empty() {
        return Err(format!(
            "{} is not started by a unit of ours — it attaches when its own service runs",
            manifest.id
        ));
    }
    if manifest.system {
        // A system service (the Mind): root's updater enables and starts it, and it is what keeps
        // it enabled at boot for as long as it is the chosen mind.
        let command = system_unit_command("start", &manifest.id);
        spawn(&manifest.id, JobKind::Start, &format!("starting {}", manifest.unit), command.clone(), None)?;
        return Ok(command);
    }
    let staged = manifest.dir.join(&manifest.unit);
    let known = unit_known(&manifest.unit);
    let mut steps: Vec<String> = Vec::new();
    if !known {
        if !staged.exists() {
            return Err(format!(
                "systemd does not know {} and there is no {} beside the harness to install",
                manifest.unit,
                manifest.unit
            ));
        }
        let user_units = crate::harness_catalogue::user_unit_dir();
        steps.push(format!("mkdir -p {}", shell_quote(&user_units.display().to_string())));
        steps.push(format!(
            "cp {} {}",
            shell_quote(&staged.display().to_string()),
            shell_quote(&user_units.display().to_string())
        ));
        steps.push("systemctl --user daemon-reload".to_string());
    }
    steps.push(format!("systemctl --user enable --now {}", shell_quote(&manifest.unit)));
    let command = steps.join(" && ");
    spawn(&manifest.id, JobKind::Start, &format!("starting {}", manifest.unit), command.clone(), None)?;
    Ok(command)
}

/// The command that starts or stops a system-service harness: root's updater, through the person's
/// sudo rule for it.
pub fn system_unit_command(verb: &str, id: &str) -> String {
    format!("sudo -n /opt/yantrik/bin/yantrik-update harness {verb} {}", shell_quote(id))
}

/// What choosing a mind does to Yantrik Mind's service (#1759, #2039). The image carries the Mind but
/// does not start it: choosing it starts it, and choosing another mind stops it, whether it ran
/// because it was chosen or because it is the default. `previous` is the saved choice, empty for a
/// person who never chose, and `default` the mind that answers for such a person
/// (`default_mind::which`); both are as they were before this choice was saved.
///
/// "start" when the Mind is chosen and was not by choice before (idempotent, whatever ran); "stop"
/// when it ran, by choice or by default, and what answers now is another mind. `None` otherwise.
pub fn mind_unit_change(previous: &str, default: &str, now: &str) -> Option<&'static str> {
    const MIND: &str = crate::memory_grants::FIRST_PARTY_MIND;
    let was_chosen = previous == MIND;
    let ran = crate::wire::settings::preference(previous, default) == MIND;
    let runs = crate::wire::settings::preference(now, default) == MIND;
    match (was_chosen, ran, runs) {
        (false, _, true) => Some("start"),
        (_, true, false) => Some("stop"),
        _ => None,
    }
}

/// Apply [`mind_unit_change`]: start goes through the harness's own start (a job its row shows),
/// stop is a quiet one-off.
pub fn apply_mind_unit_change(verb: &str) {
    let id = crate::memory_grants::FIRST_PARTY_MIND;
    match verb {
        "start" => {
            let outcome = crate::harness_catalogue::manifests()
                .get(id)
                .cloned()
                .ok_or_else(|| "this image has no Yantrik Mind manifest".to_string())
                .and_then(|m| start(&m));
            if let Err(e) = outcome {
                tracing::warn!(harness = id, kind = yantrik_ipc_transport::service_kind(&e.to_string()), "choosing the Mind did not start it");
            }
        }
        "stop" => {
            let command = system_unit_command("stop", id);
            std::thread::spawn(move || {
                let ok = Command::new("sh").arg("-c").arg(&command).status().map(|s| s.success()).unwrap_or(false);
                if !ok {
                    tracing::warn!(harness = id, "un-choosing the Mind did not stop it");
                }
            });
        }
        _ => {}
    }
}

/// Whether systemd can already see a unit by this name.
fn unit_known(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["--user", "show", unit, "--property=LoadState"])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).contains("LoadState=loaded"))
        .unwrap_or(false)
}


fn spawn(id: &str, kind: JobKind, doing: &str, command: String, then: Option<Then>) -> Result<(), String> {
    // One at a time per harness. Two `npm install -g` for the same package at once is a package
    // directory being written by two processes, and the second button press is never what was
    // meant anyway.
    let already = with_board(|board| match board.jobs.get(id) {
        Some(job) if job.running => Some(job.kind),
        _ => None,
    });
    if let Some(kind) = already {
        return Err(format!("a {} for {id} is already running", kind.verb()));
    }

    with_board(|board| {
        board.jobs.insert(
            id.to_string(),
            Job {
                kind,
                doing: doing.to_string(),
                lines: Vec::new(),
                running: true,
                error: String::new(),
            },
        );
    });

    let child = Command::new("sh")
        .arg("-lc")
        .arg(format!("{JOB_PATH_PRELUDE}{command}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            let message = format!("could not run it: {e}");
            finish(id, Some(message.clone()));
            return Err(message);
        }
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let owner = id.to_string();
    std::thread::Builder::new()
        .name(format!("harness-{}-{id}", kind.verb()))
        .spawn(move || {
            // stderr on its own thread, because npm says most of what it has to say there and a
            // reader that drains stdout first would show none of it until the process exited.
            let watcher = stderr.map(|stream| {
                let owner = owner.clone();
                std::thread::spawn(move || pump(&owner, stream))
            });
            if let Some(stream) = stdout {
                pump(&owner, stream);
            }
            if let Some(watcher) = watcher {
                let _ = watcher.join();
            }
            let outcome = match child.wait() {
                Ok(status) if status.success() => None,
                Ok(status) => Some(match status.code() {
                    Some(code) => format!("it exited {code}"),
                    None => "it was killed".to_string(),
                }),
                Err(e) => Some(format!("could not wait for it: {e}")),
            };
            let worked = outcome.is_none();
            finish(&owner, outcome);
            if let Some(then) = then.filter(|_| worked) {
                then();
            }
        })
        .map_err(|e| {
            finish(id, Some(format!("no thread to watch it: {e}")));
            format!("no thread to watch it: {e}")
        })?;

    tracing::info!(harness = %id, job = kind.verb(), "running a harness job");
    Ok(())
}

fn pump(id: &str, stream: impl std::io::Read) {
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        // Installers colour their output whether or not it is a terminal (Hermes's does), and
        // redraw progress with carriage returns. The row is text, so it gets what was said.
        let line = crate::agents::model::strip_escapes(&line);
        let line = line.trim_end().to_string();
        if line.is_empty() {
            continue;
        }
        with_board(|board| {
            if let Some(job) = board.jobs.get_mut(id) {
                job.lines.push(line);
                // Only the tail is kept. A row is a card on a settings page, and an npm install
                // that printed nine hundred lines into a `String` held in the UI for the rest of
                // the session would be a leak with a progress bar on it.
                let overflow = job.lines.len().saturating_sub(LOG_LINES);
                if overflow > 0 {
                    job.lines.drain(0..overflow);
                }
            }
        });
    }
}

fn finish(id: &str, error: Option<String>) {
    with_board(|board| {
        if let Some(job) = board.jobs.get_mut(id) {
            job.running = false;
            if let Some(error) = &error {
                job.error = format!("{} failed: {error}", job.kind.verb());
            }
        }
    });
    // What the job did to the disk (an install writes the manifest's neighbours; a start or remove
    // changes what is there) is read again now, from this job's own thread, so the Settings row
    // and every later decision see it at once and not up to a reload window later.
    crate::harness_catalogue::invalidate();
    match error {
        Some(error) => tracing::warn!(harness = %id, kind = yantrik_ipc_transport::service_kind(&error.to_string()), "a harness job failed"),
        None => tracing::info!(harness = %id, "a harness job finished"),
    }
}

/// Forget a finished job, so the row goes back to whatever the machine now says.
///
/// Called once the harness has attached: keeping "install finished" on a row that is now
/// answering questions would be the page still talking about the past.
pub fn clear_settled(attached: &[String]) {
    with_board(|board| {
        board.jobs.retain(|id, job| job.running || !attached.contains(id));
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::harness_catalogue::Manifest;
    use std::time::{Duration, Instant};

    /// These share one process-wide board, so they take turns rather than racing each other
    /// through the same harness id.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn taking_turns() -> std::sync::MutexGuard<'static, ()> {
        ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn manifest(id: &str, command: &str) -> Manifest {
        Manifest {
            id: id.to_string(),
            install: Some(Install { command: command.to_string(), doing: "doing the thing".into() }),
            ..Default::default()
        }
    }

    fn settled(id: &str) -> JobView {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let view = views().remove(id).expect("the job was never put on the board");
            if !view.running {
                return view;
            }
            assert!(Instant::now() < deadline, "the job never finished");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_job_is_running_the_moment_it_is_asked_for() {
        // The owner's requirement, and the one a row depends on: between the click and the
        // finish, the state is "installing" and not "not installed".
        let _turn = taking_turns();
        let id = "job-running";
        install(&manifest(id, "sleep 0.4; echo done")).unwrap();
        let view = views().remove(id).unwrap();
        assert!(view.running);
        assert_eq!(view.doing, "doing the thing");

        let view = settled(id);
        assert!(!view.running);
        assert_eq!(view.error, "");
        assert!(view.log.contains("done"), "{}", view.log);
    }

    #[test]
    fn output_arrives_while_it_is_still_going() {
        let _turn = taking_turns();
        let id = "job-streaming";
        install(&manifest(id, "echo first; sleep 1.5; echo last")).unwrap();

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let view = views().remove(id).unwrap();
            if view.log.contains("first") {
                assert!(view.running, "the first line arrived only after it had finished");
                break;
            }
            assert!(Instant::now() < deadline, "no output before the job ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(settled(id).log.contains("last"));
    }

    #[test]
    fn a_coloured_installer_reaches_the_row_as_plain_text() {
        // Hermes's installer colours every line even into a pipe; the row showed the escapes.
        let _turn = taking_turns();
        let id = "job-colour";
        install(&manifest(id, r"printf '\033[0;32m✓\033[0m uv ready\n'")).unwrap();
        let view = settled(id);
        assert_eq!(view.log, "✓ uv ready");
    }

    #[test]
    fn a_job_finds_what_an_earlier_job_put_in_the_per_user_bin() {
        // Pi's install fetches Node into ~/.local/bin and then runs npm from there; a session
        // PATH that lacks it was "npm: not found" on every fresh machine.
        let _turn = taking_turns();
        let id = "job-user-bin";
        install(&manifest(id, r#"case ":$PATH:" in *":$HOME/.local/bin:"*) echo on-path ;; esac"#)).unwrap();
        assert!(settled(id).log.contains("on-path"));
    }

    #[test]
    fn what_it_says_on_stderr_is_shown_too() {
        // npm says most of what it has to say on stderr, and a row that showed none of it would
        // be a spinner beside a command that had already explained itself.
        let _turn = taking_turns();
        let id = "job-stderr";
        install(&manifest(id, "echo 'npm ERR! 404 Not Found' >&2; exit 1")).unwrap();
        let view = settled(id);
        assert!(view.log.contains("404 Not Found"), "{}", view.log);
        assert_eq!(view.error, "install failed: it exited 1");
    }

    #[test]
    fn only_the_tail_of_a_talkative_command_is_kept() {
        let _turn = taking_turns();
        let id = "job-tail";
        install(&manifest(id, "for i in $(seq 1 200); do echo line $i; done")).unwrap();
        let view = settled(id);
        assert_eq!(view.log.lines().count(), LOG_LINES);
        assert!(view.log.contains("line 200"));
        assert!(!view.log.contains("line 1\n"));
    }

    #[test]
    fn a_second_press_while_it_runs_is_refused_rather_than_run_twice() {
        let _turn = taking_turns();
        let id = "job-twice";
        install(&manifest(id, "sleep 1")).unwrap();
        let again = install(&manifest(id, "sleep 1"));
        assert!(again.unwrap_err().contains("already running"));
        settled(id);
    }

    #[test]
    fn a_harness_with_nothing_to_install_says_so_instead_of_running_an_empty_shell() {
        let _turn = taking_turns();
        let bare = Manifest { id: "openclaw".into(), ..Default::default() };
        let refused = install(&bare).unwrap_err();
        assert!(refused.contains("no install command"), "{refused}");
        assert!(views().get("openclaw").is_none(), "a refusal must not leave a job on the board");
    }

    #[test]
    fn choosing_the_mind_starts_it_and_choosing_another_stops_it() {
        // (previous choice, default, now) -> what is done to the Mind's service.
        let table = [
            ("", "hermes", "mind", Some("start")),
            ("hermes", "hermes", "mind", Some("start")),
            ("mind", "hermes", "hermes", Some("stop")),
            ("mind", "hermes", "", Some("stop")),
            ("hermes", "hermes", "companion", None),
            ("mind", "hermes", "mind", None),
            // #2039 point 3: the default Mind runs without ever being chosen.
            ("", "mind", "hermes", Some("stop")),
            ("", "mind", "companion", Some("stop")),
            ("", "mind", "pi", Some("stop")),
            ("", "mind", "mind", Some("start")),
            ("pi", "mind", "mind", Some("start")),
            ("mind", "mind", "hermes", Some("stop")),
            ("mind", "mind", "", None),
            ("hermes", "mind", "", Some("start")),
        ];
        for (previous, default, now, want) in table {
            assert_eq!(mind_unit_change(previous, default, now), want, "{previous:?} -> {now:?}, default {default:?}");
        }
        assert_eq!(system_unit_command("start", "mind"), "sudo -n /opt/yantrik/bin/yantrik-update harness start 'mind'");
    }

    #[test]
    fn the_minds_manifest_starts_it_through_the_updater_and_not_the_user_manager() {
        let manifests = crate::harness_catalogue::read_manifests(&[
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses"),
        ]);
        let mind = manifests.get("mind").expect("harnesses/mind/harness.yaml");
        assert_eq!(mind.unit, "yantrik-mind.service");
        assert!(mind.system, "it is a system service, started by root's updater");
    }

    #[test]
    fn a_harness_with_no_unit_is_never_started() {
        let _turn = taking_turns();
        let bare = Manifest { id: "hermes".into(), ..Default::default() };
        let refused = start(&bare).unwrap_err();
        assert!(refused.contains("its own service"), "{refused}");
    }

    #[test]
    fn an_install_not_started_says_why_on_the_row_and_can_be_tried_again() {
        let _turn = taking_turns();
        let id = "job-refused";
        refuse(id, "Hermes was not set up: this computer cannot reach the internet.");
        let view = views().remove(id).unwrap();
        assert!(!view.running && !running(id));
        assert_eq!(view.error, "Hermes was not set up: this computer cannot reach the internet.");
        // Install again is an ordinary install, and the refusal does not stand in its way.
        install(&manifest(id, "true")).unwrap();
        assert_eq!(settled(id).error, "");
    }

    #[test]
    fn a_refusal_never_covers_a_job_that_is_running() {
        let _turn = taking_turns();
        let id = "job-refused-running";
        install(&manifest(id, "sleep 0.5")).unwrap();
        assert!(running(id));
        refuse(id, "no internet");
        let view = views().remove(id).unwrap();
        assert!(view.running && view.error.is_empty(), "{view:?}");
        settled(id);
    }

    #[test]
    fn a_finished_job_is_forgotten_once_the_harness_is_there() {
        let _turn = taking_turns();
        let id = "job-forgotten";
        install(&manifest(id, "true")).unwrap();
        settled(id);
        clear_settled(&["something-else".to_string()]);
        assert!(views().contains_key(id), "it is not attached; the row still needs its outcome");
        clear_settled(&[id.to_string()]);
        assert!(!views().contains_key(id), "it attached, so the row is about the present now");
    }

    /// #2039: the reason the default Mind cannot answer is on its row while Settings → Minds is open,
    /// which forgets the jobs that finished; it goes when it is no longer true, and a running or
    /// failed job of its own says what it says.
    #[test]
    fn a_reason_on_a_row_outlives_the_cleanup_of_finished_jobs() {
        let _turn = taking_turns();
        let id = "test-noted-mind";
        say(id, "Yantrik Mind is set up but sharing with that account is off.");
        clear_settled(&[id.to_string()]);
        assert_eq!(views()[id].error, "Yantrik Mind is set up but sharing with that account is off.");
        unsay(id);
        assert!(!views().contains_key(id), "nothing is true any more, so nothing is said");

        let note: HashMap<String, String> = [(id.to_string(), "the reason".to_string())].into();
        let failed = JobView { error: "install failed".into(), ..Default::default() };
        assert_eq!(with_notes([(id.to_string(), failed)].into(), &note)[id].error, "install failed");
        let running = JobView { running: true, ..Default::default() };
        assert!(with_notes([(id.to_string(), running)].into(), &note)[id].error.is_empty());
        assert_eq!(with_notes(HashMap::new(), &note)[id].error, "the reason");
    }
}
