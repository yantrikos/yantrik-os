//! A Mind's input reaches only a shell in the outside view (#1124, H1).

use serde_json::json;

use super::open;
use crate::command::Command;

#[test]
fn a_mind_never_types_into_the_persons_shell_and_its_own_tab_is_an_outside_one() {
    let f = open();
    assert!(!f.app.model(|m| m.tab().unwrap().outside), "the person's first shell is not wrapped");
    for (name, args) in [("run", json!({ "command": "echo INTO_PERSONS_SHELL" })), ("send_input", json!({ "text": "echo INTO_PERSONS_SHELL\n" }))] {
        assert_eq!(f.agent(name, args).unwrap_err(), crate::update::NOT_YOURS, "{name}");
    }
    f.quiet();
    assert!(!f.screen().contains("INTO_PERSONS_SHELL"), "nothing reached the person's shell");
    // Its own tab is one it opened, and that one takes input.
    f.agent("new_tab", json!({})).unwrap();
    assert!(!f.app.model(|m| m.tab().unwrap().outside), "a Mind's tab never takes the person's keyboard");
    assert!(f.app.model(|m| m.tabs.last().unwrap().outside));
    assert!(f.agent("run", json!({ "command": "echo IN_ITS_OWN" })).unwrap()["output"].as_str().unwrap().contains("IN_ITS_OWN"));
    // Wherever the person is, its input goes to its own tab and never to theirs.
    f.app.run(Command::SelectTab(0));
    f.quiet();
    assert!(f.agent("run", json!({ "command": "echo AGAIN" })).unwrap()["output"].as_str().unwrap().contains("AGAIN"));
    f.quiet();
    assert!(!f.screen().contains("AGAIN"), "nothing reached the person's shell");
    // The person's own call (yos, no agent token) is the person's act, as it was.
    assert!(f.act("run", json!({ "command": "echo PERSON_OK" })).unwrap()["output"].as_str().unwrap().contains("PERSON_OK"));
}

/// Finding 7: a tab belongs to the Mind that opened it. Another Mind's `run`, `send_input` and
/// `describe` neither type into it nor read it.
#[test]
fn a_tab_belongs_to_the_mind_that_opened_it() {
    let f = open();
    f.agent_as("tok-mind-a", "new_tab", json!({})).unwrap();
    let a_tab = f.tabs() - 1;
    assert!(f.agent_as("tok-mind-a", "run", json!({ "command": "echo SECRET_OF_A" })).unwrap()["output"].as_str().unwrap().contains("SECRET_OF_A"));
    for (name, args) in [("run", json!({ "command": "echo B_TYPES" })), ("send_input", json!({ "text": "echo B_TYPES
" }))] {
        let why = f.agent_as("tok-mind-b", name, args).unwrap_err();
        assert_eq!(why, crate::update::NOT_YOURS, "{name}: B has no tab, and the person's is not its");
    }
    f.quiet();
    f.app.run(Command::SelectTab(a_tab as i32));
    f.quiet();
    for (name, args) in [("run", json!({ "command": "echo B_TYPES" }))] {
        let why = f.agent_as("tok-mind-b", name, args).unwrap_err();
        assert_eq!(why, crate::update::NOT_THE_SAME_MIND, "{name}: A's tab is in front, and it is A's");
    }
    f.app.run(Command::SelectTab(0));
    f.quiet();
    // B's describe of A's active tab shows none of its screen or history.
    let seen = f.app.describe_as_agent("tok-mind-b").to_string();
    assert!(!seen.contains("SECRET_OF_A") && !seen.contains("B_TYPES"), "{seen}");
    // A still reads and types into its own, and B's own tab is its own.
    assert!(f.app.describe_as_agent("tok-mind-a").to_string().contains("SECRET_OF_A"));
    f.agent_as("tok-mind-b", "new_tab", json!({})).unwrap();
    assert!(f.agent_as("tok-mind-b", "run", json!({ "command": "echo B_OWN" })).unwrap()["output"].as_str().unwrap().contains("B_OWN"));
    f.app.run(Command::SelectTab(a_tab as i32));
    f.quiet();
    assert!(f.agent_as("tok-mind-b", "run", json!({ "command": "echo NOT_IN_A" })).is_err() || !f.screen().contains("NOT_IN_A"), "B never types into A's tab");
}

/// Finding 6: the person's own shell can show a workshop file, and any Mind's `describe` reads the
/// screen, so a Mind reading it is told whose it is; the person's own describe is as it was.
#[test]
fn a_mind_reading_the_persons_shell_is_told_whose_it_is() {
    let f = open();
    let seen = f.app.describe_as_agent("tok-mind-a").to_string();
    assert!(seen.contains("this is the person's own shell"), "{seen}");
    f.agent_as("tok-mind-a", "new_tab", json!({})).unwrap();
    let own = f.app.describe_as_agent("tok-mind-a").to_string();
    assert!(!own.contains("the person's own shell"), "a Mind's own tab carries no such note: {own}");
}

#[test]
fn no_shell_is_opened_in_a_workshop_for_anyone() {
    let f = open();
    let home = std::env::var("HOME").unwrap_or_default();
    let shop = yantrik_ipc_contracts::home_paths::workshops::base(std::path::Path::new(&home)).join("1000/hermes/shop").display().to_string();
    let before = f.tabs();
    for who in [true, false] {
        let args = json!({ "directory": shop });
        let why = if who { f.agent("open_directory", args) } else { f.act("open_directory", args) }.unwrap_err();
        assert!(why.contains("workshop"), "{why}");
    }
    assert_eq!(f.tabs(), before);
}

/// Decision, 9 Nov: the person's own tab is the person's act, and a Mind reads it to help with
/// their errors, with a note saying whose it is. Another Mind's tab is not read. The person reads
/// every tab whole.
#[test]
fn describe_shows_a_minds_the_persons_tab_with_a_note_and_never_another_minds() {
    let f = open();
    f.act("run", json!({ "command": "echo PERSONS_OWN_LINE" })).unwrap();
    f.quiet();
    let a_sees = f.app.describe_as_agent("tok-mind-a").to_string();
    assert!(a_sees.contains("PERSONS_OWN_LINE") && a_sees.contains("this is the person's own shell"), "{a_sees}");

    f.agent_as("tok-mind-a", "new_tab", json!({})).unwrap();
    f.agent_as("tok-mind-a", "run", json!({ "command": "echo A_PRIVATE_LINE" })).unwrap();
    f.quiet();
    let b_sees = f.app.describe_as_agent("tok-mind-b").to_string();
    assert!(!b_sees.contains("A_PRIVATE_LINE"), "{b_sees}");

    f.app.run(Command::SelectTab(1));
    f.quiet();
    let person_sees = f.app.describe().to_string();
    assert!(person_sees.contains("A_PRIVATE_LINE") && !person_sees.contains("another Mind"), "{person_sees}");
    f.app.run(Command::SelectTab(0));
    f.quiet();
    let person_first = f.app.describe().to_string();
    assert!(person_first.contains("PERSONS_OWN_LINE") && !person_first.contains("this is the person's own shell"), "{person_first}");
}

/// #1685, rule 2: a call from a harness that carries no agent identity is an unknown program, and
/// an unknown program types into no tab (owner 0 is nobody's), even where the person is.
#[test]
fn an_unknown_program_types_into_no_tab() {
    let f = open();
    for tab in [0] {
        f.app.run(Command::SelectTab(tab));
        f.quiet();
        for command in [Command::Run("echo UNKNOWN_TYPES".into()), Command::SendInput("echo UNKNOWN_TYPES\n".into())] {
            f.app.run(Command::FromMind(0, Box::new(command)));
        }
        f.quiet();
        assert!(!f.screen().contains("UNKNOWN_TYPES"), "tab {tab}: nothing was typed");
    }
    assert!(f.app.model(|m| m.notice.contains("unknown program")), "the refusal says why");
}

/// #1685, rule 3: another agent's interactive program, or any full-screen program, takes no typed
/// input from a call; a plain job still does.
#[test]
fn input_into_an_agents_session_or_a_full_screen_program_is_refused() {
    let f = open();
    let dir = std::env::temp_dir().join(format!("yos1685-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sleep = String::from_utf8(std::process::Command::new("sh").args(["-c", "command -v sleep"]).output().unwrap().stdout).unwrap();
    std::fs::copy(sleep.trim(), dir.join("claude")).unwrap();
    // The program named `claude` runs in front: refused, in the person's `run` as well.
    f.act("run", json!({ "command": format!("{}/claude 30", dir.display()) })).unwrap();
    f.quiet();
    for (name, args) in [("run", json!({ "command": "echo INTO_AGENT" })), ("send_input", json!({ "text": "echo INTO_AGENT\n" }))] {
        let why = f.act(name, args).unwrap_err();
        assert!(why.contains("interactive program"), "{name}: {why}");
    }
    // Ctrl-C is a key, not an act: the person's keyboard still interrupts it.
    f.app.run(Command::Input(vec![3]));
    let back = (0..50).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        f.quiet();
        !f.app.model(|m| m.tab().unwrap().session.job_in_front())
    });
    assert!(back, "Ctrl-C from the keyboard ended the program");
    std::thread::sleep(std::time::Duration::from_millis(300));
    f.quiet();
    assert!(f.act("run", json!({ "command": "echo AFTER" })).unwrap()["output"].as_str().unwrap().contains("AFTER"));
    // A plain job in front is not an agent: input still goes to it.
    f.act("run", json!({ "command": "sleep 30" })).unwrap();
    f.quiet();
    assert!(f.act("send_input", json!({ "text": "x" })).is_ok());
    f.app.run(Command::Input(vec![3]));
    std::thread::sleep(std::time::Duration::from_millis(400));
    f.quiet();
    // A full-screen program (the alternate screen) is refused.
    f.act("run", json!({ "command": "printf '\\033[?1049h'; sleep 30" })).unwrap();
    f.quiet();
    assert!(f.act("send_input", json!({ "text": "q" })).unwrap_err().contains("interactive program"));
    let _ = std::fs::remove_dir_all(dir);
}
