//! Whose window it is (#1742, section 3): a Mind's own Terminal window next to the person's. Each
//! window is a process of its own; here two run side by side, each with its own files, one started
//! the way the shell starts the person's and one the way it starts a Mind's (`window.json`).

use serde_json::json;
use yantrik_app::{App, Paths};
use yantrik_testing::TestApp;

use super::{environment, Fixture, PROMPT};
use crate::window::{Window, ANOTHER_MINDS_WINDOW, FILE, PERSONS_WINDOW};
use crate::Terminal;

const MIND: &str = "tok-window-mind-a";
const OTHER: &str = "tok-window-mind-b";

/// A window started with `file` left in its state folder, as the shell leaves it.
fn window(file: &str) -> Fixture {
    let f = started(file);
    f.until("the first shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
    f
}

/// The same, without waiting for the first shell: for what is true of the window whatever its shell
/// is doing (a Mind's shell is in the outside view, which needs `bwrap`). Started as the shell starts
/// a window: in profile `i<N>` of its own folder when the file names a Mind's window N.
fn started(file: &str) -> Fixture {
    started_as(file, true, false)
}

fn started_as(file: &str, own_profile: bool, for_mind: bool) -> Fixture {
    environment();
    let n = serde_json::from_str::<serde_json::Value>(file).ok().and_then(|j| j["instance"].as_u64());
    let paths = match (n, own_profile) {
        (Some(n), true) => {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let root = std::env::temp_dir().join(format!("yantrik-window-tests-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            Paths::under(&root, Terminal::ID, &format!("i{n}"))
        }
        _ => Paths::temporary(Terminal::ID),
    };
    std::fs::create_dir_all(paths.state_dir()).unwrap();
    std::fs::write(paths.state_dir().join(FILE), file).unwrap();
    let app = match for_mind {
        true => TestApp::<Terminal>::start_for_mind(paths.clone(), Vec::new(), std::sync::Arc::new(yantrik_mind::fake::FakeMind::new())),
        false => TestApp::<Terminal>::start_at(paths.clone(), Vec::new()),
    };
    Fixture { app, paths }
}

fn persons() -> Fixture {
    window(r#"{"instance":1}"#)
}

/// A Mind's window with its first shell up. That shell is in the outside view, which has a prompt
/// of its own, so this waits for the tab and not for the tests' prompt.
fn minds(n: u32, token: &str) -> Fixture {
    let f = started(&json!({ "instance": n, "token": token }).to_string());
    f.until("the Mind's first shell", |f| f.tabs() == 1);
    f
}

fn minds_unwaited(n: u32, token: &str) -> Fixture {
    started(&json!({ "instance": n, "token": token }).to_string())
}

#[test]
fn the_file_is_read_once_and_the_token_is_not_kept() {
    let f = minds_unwaited(2, MIND);
    assert!(!f.paths.state_dir().join(FILE).exists(), "removed once read");
    let owner = f.app.model(|m| m.window);
    assert!(matches!(owner, Window::Mind { instance: 2, .. }));
    let seen = format!("{:?}", f.app.model(|m| m.window));
    assert!(!seen.contains(MIND), "only a hash is held: {seen}");
}

#[test]
fn a_mind_acting_on_the_persons_window_is_refused_and_nothing_changes() {
    let f = persons();
    let (tabs, pids) = (f.tabs(), f.pids());
    for (name, args) in [
        ("new_tab", json!({})),
        ("open_directory", json!({ "directory": "/tmp" })),
        ("run", json!({ "command": "echo NOT_HERE" })),
        ("send_input", json!({ "text": "echo NOT_HERE\n" })),
        ("set_layout", json!({ "panes": 2 })),
        ("split_pane", json!({ "direction": "right" })),
        ("set_opacity", json!({ "percent": 70 })),
    ] {
        assert_eq!(f.agent(name, args).unwrap_err(), PERSONS_WINDOW, "{name}");
    }
    assert_eq!((f.tabs(), f.pids()), (tabs, pids), "the person's tabs are as they were");
    assert!(!f.screen().contains("NOT_HERE"));
    assert_eq!(f.app.model(|m| m.pane_count()), 1);
    assert_eq!(f.app.model(|m| m.see_through), 100);
    // The person's own call is the person's.
    f.act("new_tab", json!({})).unwrap();
    f.until("the person's second tab", |f| f.tabs() == 2);
}

#[test]
fn a_minds_window_starts_with_the_minds_own_shell_and_its_run_lands_there() {
    let f = minds(2, MIND);
    let (owned, outside) = f.app.model(|m| (m.tab().and_then(|t| t.owner), m.tab().is_some_and(|t| t.outside)));
    assert_eq!(owned, Window::of(Some(2), Some(MIND)).owner(), "the first tab is the Mind's");
    assert!(outside, "in the outside view: no sudo, no `yos`, only visible folders");
    let said = f.agent_as(MIND, "run", json!({ "command": "echo MINDS_OWN_WINDOW" })).unwrap();
    assert!(said["output"].as_str().unwrap().contains("MINDS_OWN_WINDOW"), "{said}");
    assert!(f.screen().contains("MINDS_OWN_WINDOW"));
}

#[test]
fn another_mind_is_refused_in_a_minds_window_and_so_is_an_unknown_program() {
    let f = minds(3, MIND);
    let before = f.tabs();
    assert_eq!(before, 1);
    for (name, args) in [("run", json!({ "command": "echo NOT_B" })), ("new_tab", json!({})), ("split_pane", json!({ "direction": "down" }))] {
        assert_eq!(f.agent_as(OTHER, name, args).unwrap_err(), ANOTHER_MINDS_WINDOW, "{name}");
    }
    assert!(!f.screen().contains("NOT_B"));
    assert_eq!(f.tabs(), before);
}

#[test]
fn a_minds_window_next_to_the_persons_leaves_the_persons_window_tabs_panes_and_focus_alone() {
    let person = persons();
    person.act("set_layout", json!({ "panes": 2 })).unwrap();
    person.until("two panes", |f| f.app.model(|m| m.pane_count()) == 2);
    person.act("new_tab", json!({})).unwrap();
    person.until("two tabs", |f| f.app.model(|m| m.groups.len()) == 2);
    let before = person.app.model(|m| (m.tabs.len(), m.groups.iter().map(|g| (g.panes.len(), g.focus)).collect::<Vec<_>>(), m.active, m.pane_count()));
    let pids = person.pids();

    let mind = minds(2, MIND);
    mind.agent_as(MIND, "run", json!({ "command": "echo ONLY_IN_THE_MINDS" })).unwrap();
    mind.agent_as(MIND, "new_tab", json!({})).unwrap();
    mind.until("the Mind's second tab", |f| f.tabs() == 2);
    assert!(person.agent("run", json!({ "command": "echo NO" })).is_err(), "and the Mind cannot reach across by naming the person's window");

    person.quiet();
    let after = person.app.model(|m| (m.tabs.len(), m.groups.iter().map(|g| (g.panes.len(), g.focus)).collect::<Vec<_>>(), m.active, m.pane_count()));
    assert_eq!(before, after);
    assert_eq!(person.pids(), pids);
    assert!(person.screens().iter().all(|s| !s.contains("ONLY_IN_THE_MINDS")));
}

#[test]
fn describe_names_each_window_and_says_whose_it_is() {
    let person = persons();
    let mind = minds_unwaited(4, MIND);
    let p = person.state();
    let m = mind.state();
    assert_eq!(p["window"], json!("terminal"));
    assert_eq!(p["window_owner"], json!("person"));
    assert_eq!(m["window"], json!("terminal#4"));
    let who = crate::view_panes::mind_name(crate::owner::of_token(MIND));
    assert_eq!(m["window_owner"], json!(who));
    let summary = mind.app.describe()["summary"].as_str().unwrap().to_string();
    assert!(summary.starts_with(&format!("terminal#4 \u{2014} {who}'s window")), "{summary}");
    assert!(person.app.describe()["summary"].as_str().unwrap().starts_with("Terminal"), "the person's keeps its line");
}

/// A Mind's window as Mind View starts it: `YANTRIK_FOR_MIND` set, so the window is a read-only
/// copy for the person, and its own Mind acts in it all the same.
fn in_mind_view(n: u32, token: &str) -> Fixture {
    let f = started_as(&json!({ "instance": n, "token": token }).to_string(), true, true);
    f.until("the Mind's first shell", |f| f.tabs() == 1);
    f
}

#[test]
fn a_minds_window_in_mind_view_works_for_its_owner_and_refuses_everyone_else() {
    let f = in_mind_view(2, MIND);
    assert!(f.app.model(|m| m.for_mind), "drawn for Mind View");
    assert!(!f.paths.state_dir().join(FILE).exists(), "the token's file is gone");
    assert!(matches!(f.app.model(|m| m.window), Window::Mind { instance: 2, .. }));
    let (owned, outside) = f.app.model(|m| (m.tab().and_then(|t| t.owner), m.tab().is_some_and(|t| t.outside)));
    assert_eq!(owned, Window::of(Some(2), Some(MIND)).owner(), "the first shell is the Mind's");
    assert!(outside, "in the outside view");

    let said = f.agent_as(MIND, "run", json!({ "command": "echo OWN_IN_MIND_VIEW" })).unwrap();
    assert!(said["output"].as_str().unwrap().contains("OWN_IN_MIND_VIEW"), "{said}");
    f.agent_as(MIND, "new_tab", json!({})).unwrap();
    f.until("the second tab", |f| f.tabs() == 2);
    let all_its = f.app.model(|m| m.tabs.iter().all(|t| t.outside && t.owner == Window::of(Some(2), Some(MIND)).owner()));
    assert!(all_its, "every tab is the Mind's, in the outside view");
    let own = f.app.describe_as_agent(MIND);
    assert_ne!(own["state"]["directory"], json!(yantrik_app::for_mind::HIDDEN), "its own folders are not hidden from it: {own}");
    assert_ne!(own["state"]["recent_output"], json!(yantrik_app::for_mind::HIDDEN), "nor its screen");
    let other = f.app.describe_as_agent(OTHER)["state"]["recent_output"].clone();
    assert!(other.is_null() || other == json!(yantrik_app::for_mind::HIDDEN), "another Mind reads none of it: {other}");

    // Another Mind, and an unknown program, are refused.
    let (tabs, pids) = (f.tabs(), f.pids());
    for (name, args) in [("run", json!({ "command": "echo NOT_B" })), ("new_tab", json!({}))] {
        // In Mind View the copy is read-only for everyone but its owner, and that is said first.
        let why = f.agent_as(OTHER, name, args).unwrap_err();
        assert!(why == ANOTHER_MINDS_WINDOW || why == yantrik_app::for_mind::READ_ONLY, "{name}: {why}");
    }
    f.app.run(crate::command::Command::FromMind(0, Box::new(crate::command::Command::NewTab)));
    f.quiet();
    assert_eq!((f.tabs(), f.pids()), (tabs, pids));
    assert!(!f.screen().contains("NOT_B"));
    // The person, looking through Mind View, still types nothing and sees nothing.
    f.app.run(crate::command::Command::Input(b"echo PERSON\r".to_vec()));
    f.quiet();
    assert_eq!(f.app.describe()["state"]["recent_output"], json!(yantrik_app::for_mind::HIDDEN), "the person's describe stays masked");
}

#[test]
fn a_file_in_the_persons_profile_or_another_windows_is_deleted_and_the_window_stays_the_persons() {
    for (n, own) in [(2u32, false), (5, true)] {
        let file = json!({ "instance": n, "token": MIND }).to_string();
        let f = match own {
            // Window 5's file left in profile i2.
            true => {
                environment();
                let root = std::env::temp_dir().join(format!("yantrik-window-tests-wrong-{}", std::process::id()));
                let paths = Paths::under(&root, Terminal::ID, "i2");
                std::fs::create_dir_all(paths.state_dir()).unwrap();
                std::fs::write(paths.state_dir().join(FILE), &file).unwrap();
                Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths }
            }
            // Window 2's file left in the person's default profile.
            false => started_as(&file, false, false),
        };
        assert!(!f.paths.state_dir().join(FILE).exists(), "n={n}: deleted");
        assert_eq!(f.app.model(|m| m.window), Window::Person, "n={n}");
        assert_eq!(f.agent_as(MIND, "new_tab", json!({})).unwrap_err(), PERSONS_WINDOW);
    }
}

#[test]
fn no_file_and_a_malformed_file_make_the_persons_window_whatever_the_profile() {
    for text in [None, Some("{ nope"), Some("")] {
        environment();
        let paths = Paths::under(&std::env::temp_dir().join(format!("yantrik-window-tests-none-{}-{}", std::process::id(), text.map_or(0, str::len))), Terminal::ID, "i2");
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        if let Some(text) = text {
            std::fs::write(paths.state_dir().join(FILE), text).unwrap();
        }
        let app = TestApp::<Terminal>::start_at(paths.clone(), Vec::new());
        assert_eq!(app.model(|m| m.window), Window::Person, "{text:?}");
        assert!(!paths.state_dir().join(FILE).exists());
    }
}

#[test]
fn a_minds_window_never_restores_an_earlier_windows_layout_and_every_pane_is_the_minds() {
    environment();
    let root = std::env::temp_dir().join(format!("yantrik-window-tests-fresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::under(&root, Terminal::ID, "i2");
    // What an earlier window left: a saved layout of three panes in the settings.
    std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
    std::fs::write(
        paths.config_file(),
        r#"{"tabs":[{"folders":["/tmp","/tmp","/tmp"],"sizes":[],"focus":0}],"active":0}"#,
    )
    .unwrap();
    std::fs::create_dir_all(paths.state_dir()).unwrap();
    std::fs::write(paths.state_dir().join(FILE), json!({ "instance": 2, "token": MIND }).to_string()).unwrap();
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    f.until("the first shell", |f| f.tabs() >= 1);
    f.quiet();
    assert_eq!(f.tabs(), 1, "nothing restored");
    // A person's button in the Mind's window, a split and a restart start the Mind's shells too.
    f.app.run(crate::command::Command::Do(crate::command::Do::New));
    f.app.run(crate::command::Command::Do(crate::command::Do::SplitRight));
    f.until("three shells", |f| f.tabs() == 3);
    let all = f.app.model(|m| m.tabs.iter().all(|t| t.outside && t.owner == Window::of(Some(2), Some(MIND)).owner()));
    assert!(all, "no shell of a person's in a Mind's window");
}

/// The runner's own start check, for a window started the way the shell starts a Mind's: drawn for
/// a Mind, profile `i2`, with an owner file. It is not refused (round 8: it was, and the Mind got
/// no window). The person's Terminal drawn for a Mind, and other profiles, still are.
#[test]
fn a_minds_window_is_not_refused_by_the_start_check() {
    use yantrik_app::Boot;
    /// A folder of this test's own, removed when it ends, an assert that failed included.
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let root = Scratch(std::env::temp_dir().join(format!(
        "yantrik-start-check-{}-{nanos}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )));
    let boot = |profile: &str, for_mind: bool, file: bool| {
        let paths = Paths::under(&root.0, Terminal::ID, profile);
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        if file {
            std::fs::write(paths.state_dir().join(FILE), json!({ "instance": 2, "token": MIND }).to_string()).unwrap();
        }
        let (boot, _store) = Boot::<<Terminal as App>::Settings>::open_as(
            paths,
            Vec::new(),
            std::sync::Arc::new(yantrik_mind::fake::FakeMind::new()),
            yantrik_app::services::Services::fakes(),
            for_mind,
        )
        .expect("a boot");
        let refusal = yantrik_app::runner::start_refusal::<Terminal>(&boot);
        (refusal, Paths::under(&root.0, Terminal::ID, profile))
    };
    let (refusal, paths) = boot("i2", true, true);
    assert_eq!(refusal, None, "a Mind's window, with its owner file");
    assert_eq!(
        Window::read(&paths),
        Window::Mind { instance: 2, owner: crate::owner::of_token(MIND) },
        "and the window it would start is a Mind's"
    );
    let boot = |profile: &str, for_mind: bool, file: bool| boot(profile, for_mind, file).0;
    assert!(boot("default", true, false).is_some(), "the person's Terminal, drawn for a Mind");
    assert!(boot("i1", true, true).is_some());
    assert!(boot("i02", true, true).is_some());
    assert_eq!(boot("i2", false, true), None, "not drawn for a Mind: nothing to refuse");
}
