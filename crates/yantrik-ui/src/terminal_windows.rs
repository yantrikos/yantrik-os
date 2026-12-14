//! A Mind's own Terminal windows (#1742, section 3).
//!
//! `open_app terminal` from a Mind used to focus the person's window (the shell enforces one
//! window per app) and the Mind worked in a tab inside it. Now it starts a **new** Terminal window,
//! a second process of its own: its own files (`$YANTRIK_HOME`), its own instance
//! (`$YANTRIK_PROFILE` = `i<N>`, so the socket is `app-terminal.i<N>.sock`) and its own name,
//! `terminal#N`, which `yos ls` lists and `describe` and `act` take. The person's window, tabs,
//! panes and focus are never touched. The window knows whose it is from a file left in its state
//! folder (`apps/terminal/src/window.rs`), and refuses every other Mind; the person's window
//! refuses every Mind.
//!
//! This file is what the shell decides: the names, which number a Mind's window is, whether it
//! has one already, and what the new process is started with.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The app a Mind gets its own window of.
pub const APP: &str = "terminal";

/// The first number a Mind's window has: 1 is the person's.
pub const FIRST: u32 = 2;

/// The id a window is launched, registered and answers under: `terminal.i2`.
pub fn app_id(n: u32) -> String {
    format!("{APP}.i{n}")
}

/// The name a Mind reads and passes: `terminal#2`.
pub fn name(n: u32) -> String {
    format!("{APP}#{n}")
}

/// The number in `terminal#2`, or `None` for anything else (`terminal`, `terminal#1`, `terminal#x`).
pub fn parse(name: &str) -> Option<u32> {
    let n: u32 = name.trim().strip_prefix(APP)?.strip_prefix('#')?.parse().ok()?;
    (FIRST..=9999).contains(&n).then_some(n)
}

/// The number of the window `app_id` (`terminal.i2`) is, if it is a Mind's.
pub fn number_of(app_id: &str) -> Option<u32> {
    let n: u32 = app_id.strip_prefix(APP)?.strip_prefix(".i")?.parse().ok()?;
    (FIRST..=9999).contains(&n).then_some(n)
}

/// What `open_app terminal` does for a Mind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// It has a window already, still open: that one, not another.
    Reuse(u32),
    /// A new window, with this number.
    Start(u32),
}

#[derive(Default)]
struct Windows {
    /// The last number given; numbers are not reused while the shell lives, so a name never
    /// means two windows.
    last: u32,
    /// Each window the shell started: its number, the Mind it is for and the folder it keeps its files in.
    started: Vec<(u32, String, PathBuf)>,
}

static WINDOWS: Mutex<Option<Windows>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Windows) -> T) -> T {
    let mut guard = WINDOWS.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(Windows::default))
}

/// Which window `mind` gets: the one it has if it is still open (`open(n)` says), else a new one.
/// Decided and recorded together, so two calls in one instant are two numbers.
pub fn plan(mind: &str, root: &Path, open: impl Fn(u32) -> bool) -> Plan {
    with(|w| {
        if let Some((n, _, _)) = w.started.iter().find(|(n, who, _)| who == mind && open(*n)) {
            return Plan::Reuse(*n);
        }
        w.last = w.last.max(FIRST - 1) + 1;
        let n = w.last;
        w.started.push((n, mind.to_string(), home_of(root, n)));
        Plan::Start(n)
    })
}

/// The folder window `n` keeps its files under: its own, so it never reads or writes the person's.
pub fn home_of(root: &Path, n: u32) -> PathBuf {
    root.join(n.to_string())
}

/// The Mind window `n` is for, if the shell started it.
pub fn owner_of(n: u32) -> Option<String> {
    with(|w| w.started.iter().find(|(m, _, _)| *m == n).map(|(_, who, _)| who.clone()))
}

/// Whether `mind` may act on the window called `name` (`terminal#2`): only on one it opened. The
/// person's `terminal` is no Mind's. The window enforces the same itself; this is the answer the
/// shell gives where it can say so first.
pub fn may_act(mind: &str, name: &str) -> Result<(), String> {
    match parse(name) {
        None => Err(format!("`{name}` is the person's own Terminal; a Mind acts only on a Terminal window it opened (`open_app terminal`).")),
        Some(n) if owner_of(n).as_deref() == Some(mind) => Ok(()),
        Some(_) => Err(format!("`{name}` was opened by another Mind; `open_app terminal` starts one of yours.")),
    }
}

/// What the new process is started with, for the window `app_id` if it is one the shell planned:
/// its own files and its own instance, so it is a second window and not the person's.
pub fn env_for(app_id: &str) -> Vec<(&'static str, String)> {
    let Some(n) = number_of(app_id) else { return Vec::new() };
    let Some(home) = with(|w| w.started.iter().find(|(m, _, _)| *m == n).map(|(_, _, home)| home.clone())) else {
        return Vec::new();
    };
    vec![("YANTRIK_HOME", home.display().to_string()), ("YANTRIK_PROFILE", format!("i{n}"))]
}

/// Where the shell leaves a window the Mind it is for, before it starts it. The layout is
/// `Paths::under` (`<home>/state/yantrik/terminal`), pinned by a test in the Terminal.
pub fn window_file(home: &Path) -> PathBuf {
    home.join("state").join("yantrik").join(APP).join("window.json")
}

/// Leave the window its number and its Mind's token, readable by this account only. Read once by
/// the window and removed.
pub fn leave(home: &Path, n: u32, token: &str) -> std::io::Result<()> {
    use std::io::Write;
    let file = window_file(home);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(&file);
    let text = serde_json::json!({ "instance": n, "token": token }).to_string();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file)?;
        f.write_all(text.as_bytes())
    }
    #[cfg(not(unix))]
    {
        std::fs::File::create(&file)?.write_all(text.as_bytes())
    }
}

/// The folder the Mind windows keep their files in: this session's runtime folder, private to the
/// account, so what a Mind's Terminal keeps goes when the session does.
pub fn root() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir);
    base.join("yantrik-mind-terminals")
}

/// The answer's note: what the Mind has and how to reach it.
pub fn note(n: u32, reused: bool) -> String {
    let lead = if reused { "You already have this Terminal window open: not another." } else { "A new Terminal window of your own." };
    format!(
        "{lead} Its name is `{}`: `describe {0}` reads it and `act {0} <action>` drives it (`run`, `send_input`, `new_tab`, `set_layout`...). \
         It is not the person's Terminal, which you do not act on, and the person's windows, tabs and panes were not touched.",
        name(n)
    )
}

/// Whether the Mind window `n` answers on its socket, which is what a window that is up does.
pub fn answers(n: u32) -> bool {
    yantrik_app_runtime::control::running_apps().iter().any(|id| *id == app_id(n))
}

/// `open_app terminal` for a Mind: its own window, started if it has none open, and what to answer.
/// `None` when the caller is not a Mind the shell can name and prove (the person, or a caller with
/// no agent identity): the launch goes the way it always went, to the person's window.
pub fn open_for_mind(catalogue: &[crate::apps::DesktopEntry]) -> Result<Option<serde_json::Value>, String> {
    let (Some(mind), Some(token)) = (crate::mind_view::mind_id_now(), yantrik_app_runtime::control::agent_token()) else {
        return Ok(None);
    };
    let open = |n: u32| crate::running::is_running(&app_id(n)) || answers(n);
    let n = match plan(&mind, &root(), open) {
        Plan::Reuse(n) => {
            return Ok(Some(serde_json::json!({
                "launching": APP, "describe_as": name(n), "window": "appeared", "instance": name(n), "note": note(n, true),
            })));
        }
        Plan::Start(n) => n,
    };
    start(n, &token, catalogue)?;
    let answer = serde_json::json!({ "launching": APP, "describe_as": name(n), "instance": name(n), "note": note(n, false) });
    let wait = move || {
        let id = app_id(n);
        let mut probe = move || {
            if let Some(failure) = crate::running::last_launch_failure(&id) {
                return match failure.status.strip_prefix(crate::mind_landing::REFUSED) {
                    Some(why) => crate::mind_landing::Seen::Refused(why.to_string()),
                    None => crate::mind_landing::Seen::Failed(format!("`{}` exited with {} after {} ms, before it showed a window", failure.binary, failure.status, failure.lived_ms)),
                };
            }
            if !answers(n) {
                return crate::mind_landing::Seen::Nothing;
            }
            let place = if crate::mind_view::is_mind_view_app(&id) { crate::mind_landing::Place::MindView } else { crate::mind_landing::Place::Desktop };
            crate::mind_landing::Seen::Window(place)
        };
        let seen = crate::mind_landing::wait_for_window(&mut probe, crate::mind_landing::BUDGET, crate::mind_landing::STEP);
        crate::mind_landing::answer(answer, &name(n), seen)
    };
    yantrik_app_runtime::control::answer_later(wait)
        .map(|()| Some(serde_json::json!({ "answering": "off the UI thread" })))
        .or_else(|wait| wait().map(Some))
}

/// Start window `n` for the Mind whose token is `token`, through the dock's own launch (the
/// registry, the reaper, Mind View's seat when that is where the Mind's apps go).
fn start(n: u32, token: &str, catalogue: &[crate::apps::DesktopEntry]) -> Result<(), String> {
    let (_, entry) = crate::surfaces::find(APP, catalogue).ok_or("Terminal is not installed on this machine")?;
    let argv = crate::apps::exec_argv(&entry.exec, None);
    let (bin, rest) = argv.split_first().ok_or("Terminal's entry runs nothing")?;
    let args: Vec<&str> = rest.iter().map(String::as_str).collect();
    let home = home_of(&root(), n);
    leave(&home, n, token).map_err(|e| format!("Could not prepare a Terminal window of your own: {e}"))?;
    crate::wire::dock::spawn_app_in(&app_id(n), bin, &args, None);
    Ok(())
}

/// Forget everything (tests).
#[cfg(test)]
pub fn reset() {
    *WINDOWS.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// The registry is the process's; the tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn names_and_ids_go_both_ways_and_one_is_the_persons() {
        assert_eq!(name(2), "terminal#2");
        assert_eq!(app_id(2), "terminal.i2");
        assert_eq!(parse("terminal#2"), Some(2));
        assert_eq!(parse(" terminal#17 "), Some(17));
        for not in ["terminal", "terminal#1", "terminal#0", "terminal#x", "terminal#", "notes#2", "terminal#2#3", "terminal#-2"] {
            assert_eq!(parse(not), None, "{not}");
        }
        assert_eq!(number_of("terminal.i3"), Some(3));
        for not in ["terminal", "terminal.i1", "terminal.work", "notes.i3", "terminal.i"] {
            assert_eq!(number_of(not), None, "{not}");
        }
    }

    #[test]
    fn a_mind_gets_a_window_of_its_own_numbered_from_two_and_then_the_same_one() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let up = |_: u32| true;
        assert_eq!(plan("agent:a", root, up), Plan::Start(2), "the person's is 1 whether open or not");
        assert_eq!(plan("agent:a", root, up), Plan::Reuse(2), "still open: that one");
        assert_eq!(plan("agent:b", root, up), Plan::Start(3), "another Mind, another window");
        assert_eq!(plan("agent:a", root, |_| false), Plan::Start(4), "closed: a new one, and 2 is not given again");
        assert_eq!(owner_of(2).as_deref(), Some("agent:a"));
        assert_eq!(owner_of(3).as_deref(), Some("agent:b"));
        assert_eq!(owner_of(9), None);
    }

    #[test]
    fn a_mind_may_act_only_on_a_window_it_opened() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/x");
        plan("agent:a", root, |_| true);
        plan("agent:b", root, |_| true);
        assert!(may_act("agent:a", "terminal#2").is_ok());
        assert!(may_act("agent:b", "terminal#2").unwrap_err().contains("another Mind"));
        assert!(may_act("agent:a", "terminal").unwrap_err().contains("person's own"));
        assert!(may_act("agent:a", "terminal#9").unwrap_err().contains("another Mind"), "a window the shell did not start for it is not its");
    }

    #[test]
    fn the_new_process_is_a_second_instance_on_files_of_its_own() {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        reset();
        let root = Path::new("/run/user/1000/yantrik-mind-terminals");
        let Plan::Start(n) = plan("agent:a", root, |_| true) else { panic!() };
        let env: HashMap<_, _> = env_for(&app_id(n)).into_iter().collect();
        assert_eq!(env["YANTRIK_PROFILE"], "i2");
        assert_eq!(env["YANTRIK_HOME"], "/run/user/1000/yantrik-mind-terminals/2");
        assert!(env_for("terminal").is_empty(), "the person's is started as it always was");
        assert!(env_for("notes").is_empty());
        assert!(env_for("terminal.i77").is_empty(), "and one the shell did not plan is not given a home");
    }

    #[test]
    fn the_window_is_left_its_token_privately_and_once() {
        let dir = std::env::temp_dir().join(format!("yantrik-terminal-window-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        leave(&dir, 5, "tok-x").unwrap();
        let file = window_file(&dir);
        let said: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((said["instance"].as_u64(), said["token"].as_str()), (Some(5), Some("tok-x")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        leave(&dir, 6, "tok-y").unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("tok-y"), "a second leave replaces the first");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_note_names_the_window_and_says_the_persons_was_not_touched() {
        let said = note(3, false);
        assert!(said.contains("terminal#3") && said.contains("describe terminal#3") && said.contains("act terminal#3"), "{said}");
        assert!(said.contains("not the person's") && said.contains("not touched"), "{said}");
        assert!(note(3, true).contains("already"));
    }
}
