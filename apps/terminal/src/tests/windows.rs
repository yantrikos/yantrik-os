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
/// is doing (a Mind's shell is in the outside view, which needs `bwrap`).
fn started(file: &str) -> Fixture {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    std::fs::create_dir_all(paths.state_dir()).unwrap();
    std::fs::write(paths.state_dir().join(FILE), file).unwrap();
    Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths }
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
