use super::*;
use serde_json::json;
use std::cell::{Cell, RefCell};

const ME: u32 = 1000;
const PID: i32 = 4242;
const EXE: &str = "/usr/bin/notepad-thing";

fn windows() -> Value {
    json!({ "windows": [
        { "app": "Notepad", "title": "todo.txt", "role": "frame", "pid": PID, "id": "w1" },
        { "app": "Notepad", "title": "Settings", "role": "dialog", "pid": PID, "id": "w2" },
        { "app": "Other", "title": "todo.txt", "role": "frame", "pid": 99, "id": "w9" },
    ], "count": 3, "unanswered": 0 })
}
fn front(id: &str) -> Value {
    json!({ "seq": 1, "front": { "id": id, "title": "x" } })
}
fn tree() -> Value {
    json!({
        "summary": "Notepad: todo.txt",
        "elements": [
            { "role": "text", "name": "Body", "text": "buy milk", "id": "e1" },
            { "role": "push button", "name": "Save", "id": "e2" },
            { "role": "panel", "id": "e3" },
        ],
        "secrets_left_out": 1,
        "cut": false,
    })
}

/// A fake world, with a count of every call that touched a11y, the card or the store.
struct World {
    private_mode: bool,
    list: Vec<String>,
    uid: Option<u32>,
    windows: Result<Value, String>,
    now: Result<Value, String>,
    describe: Result<Value, String>,
    model: Model,
    always: Vec<String>,
    answer: Answer,
    a11y_calls: Cell<u32>,
    asked: Cell<u32>,
    remembered: RefCell<Vec<(String, String)>>,
    panic_on_a11y: bool,
}

fn world() -> World {
    World {
        private_mode: false,
        list: vec!["yantrik-vault".into(), "keepassxc".into()],
        uid: Some(ME),
        windows: Ok(windows()),
        now: Ok(front("w1")),
        describe: Ok(tree()),
        model: Model::Local,
        always: Vec::new(),
        answer: Answer::Once,
        a11y_calls: Cell::new(0),
        asked: Cell::new(0),
        remembered: RefCell::new(Vec::new()),
        panic_on_a11y: false,
    }
}

fn read(w: &World, app: &str, title: &str, pid: i32) -> Reading {
    let touch = || {
        assert!(!w.panic_on_a11y, "a11y was called before the never-read rules");
        w.a11y_calls.set(w.a11y_calls.get() + 1);
    };
    let uid_of = |_: i32| w.uid;
    let exe_of = |_: i32| Some(EXE.to_string());
    let windows = || { touch(); w.windows.clone() };
    let now = || { touch(); w.now.clone() };
    let describe = |_: &str| { touch(); w.describe.clone() };
    let model = || w.model.clone();
    let always = |exe: &str| w.always.iter().any(|a| a == exe);
    let ask = |_: &str| { w.asked.set(w.asked.get() + 1); w.answer };
    let remember = |exe: &str, app: &str| w.remembered.borrow_mut().push((exe.into(), app.into()));
    read_foreign(app, title, pid, &Env {
        private_mode: w.private_mode,
        private_list: &w.list,
        own_uid: ME,
        uid_of: &uid_of,
        exe_of: &exe_of,
        windows: &windows,
        now: &now,
        describe: &describe,
        model: &model,
        always: &always,
        ask: &ask,
        remember: &remember,
    })
}

fn is_tree(r: &Reading) -> bool {
    matches!(r, Reading::Tree { .. })
}

#[test]
fn a_proved_window_gives_its_tree() {
    let w = world();
    let r = read(&w, "notepad", "todo.txt", PID);
    let Reading::Tree { elements_text, secrets_left_out, cut, card, summary, .. } = &r else { panic!("{r:?}") };
    assert!(elements_text.contains("text: Body \u{2014} buy milk"));
    assert!(elements_text.contains("push button: Save"));
    assert!(!elements_text.contains("panel"), "an element with no name or text is not a line");
    assert_eq!((*secrets_left_out, *cut, *card), (1, false, "not asked"));
    assert_eq!(summary, "Notepad: todo.txt");
    assert_eq!((r.sees(), r.scope(), r.pid_matched()), ("tree", "tree", true));
}

#[test]
fn a_tree_cut_short_says_so() {
    let mut w = world();
    w.describe = Ok(json!({ "summary": "s", "elements": [{"role":"text","name":"a"}], "secrets_left_out": 0, "cut": true }));
    assert_eq!(read(&w, "notepad", "todo.txt", PID).scope(), "tree_cut");
    // A reply that does not say is a cut one.
    w.describe = Ok(json!({ "summary": "s", "elements": [{"role":"text","name":"a"}] }));
    assert_eq!(read(&w, "notepad", "todo.txt", PID).scope(), "tree_cut");
}

#[test]
fn each_failed_proof_gives_the_title_not_the_tree() {
    let w = world();
    // pid mismatch: the compositor's client is not the bus's pid of any window titled so.
    assert_eq!(read(&w, "notepad", "todo.txt", 7), Reading::TitleBecause(Why::NotProved));
    // Two windows of the pid with the same title.
    let mut two = world();
    two.windows = Ok(json!([
        { "title": "todo.txt", "pid": PID, "id": "w1" },
        { "title": "todo.txt", "pid": PID, "id": "w2" },
    ]));
    assert_eq!(read(&two, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    // None in front.
    let mut back = world();
    back.now = Ok(front("w2"));
    assert_eq!(read(&back, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    back.now = Ok(json!({ "front": null }));
    assert_eq!(read(&back, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    // The title is not the compositor's.
    assert_eq!(read(&w, "notepad", "other title", PID), Reading::TitleBecause(Why::NotProved));
    // a11y refuses (Private mode) or fails.
    let mut refused = world();
    refused.windows = Err("PRIVATE: the person has turned on Private mode".into());
    assert_eq!(read(&refused, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    let mut no_now = world();
    no_now.now = Err("nothing".into());
    assert_eq!(read(&no_now, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    // No pid, no title.
    assert_eq!(read(&w, "notepad", "todo.txt", 0), Reading::TitleBecause(Why::NotProved));
    assert_eq!(read(&w, "notepad", "", PID), Reading::TitleBecause(Why::NotProved));
    // An empty tree is no tree.
    let mut empty = world();
    empty.describe = Ok(json!({ "summary": "x", "elements": [{"role":"panel"}], "secrets_left_out": 0, "cut": false }));
    assert_eq!(read(&empty, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
    empty.describe = Err("gone".into());
    assert_eq!(read(&empty, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
}

#[test]
fn another_users_window_is_never_looked_into() {
    let mut w = world();
    w.uid = Some(0);
    w.panic_on_a11y = true;
    assert_eq!(read(&w, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::OtherAccount));
    w.uid = None;
    assert_eq!(read(&w, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::NotProved));
}

#[test]
fn the_private_list_and_private_mode_come_before_any_a11y_call() {
    let mut w = world();
    w.panic_on_a11y = true;
    for app in ["keepassxc", "KeePassXC", " keepassxc "] {
        assert_eq!(read(&w, app, "todo.txt", PID), Reading::TitleBecause(Why::Private), "{app}");
    }
    w.private_mode = true;
    assert_eq!(read(&w, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::Private));
    // And an empty list closes everything (the compiled list failed to load).
    let mut none = world();
    none.list.clear();
    none.panic_on_a11y = true;
    assert_eq!(read(&none, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::Private));
}

#[test]
fn a_local_model_never_asks_and_an_online_one_does() {
    let mut w = world();
    assert!(is_tree(&read(&w, "notepad", "todo.txt", PID)));
    assert_eq!(w.asked.get(), 0, "local never asks");
    w.model = Model::Online("Groq".into());
    let r = read(&w, "notepad", "todo.txt", PID);
    assert_eq!(w.asked.get(), 1, "online asks");
    assert_eq!(r.card(), "once");
    assert!(w.remembered.borrow().is_empty(), "just this once stores nothing");
}

#[test]
fn keep_it_here_puts_no_tree_in_the_turn_and_never_describes() {
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.answer = Answer::Local;
    let r = read(&w, "notepad", "todo.txt", PID);
    assert_eq!(r, Reading::TitleBecause(Why::KeptLocal));
    assert_eq!(r.scope(), "kept_local");
    let (_, state) = tree_part(&r, "n0nce");
    assert!(state.is_empty());
    let said = crate::control_ask_window::prompt("what is this", "notepad", "todo.txt", &r, "n0nce");
    assert!(!said.contains("buy milk") && !said.contains("Body"));
    assert_eq!(w.a11y_calls.get(), 2, "windows and now only: the tree was never described");
    assert!(w.remembered.borrow().is_empty());
}

#[test]
fn an_unanswered_card_answers_from_the_title_and_says_so() {
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.answer = Answer::Unanswered;
    let r = read(&w, "notepad", "todo.txt", PID);
    assert_eq!((r.scope(), r.card()), ("unanswered", "unanswered"));
    assert_eq!(w.a11y_calls.get(), 2);
}

#[test]
fn always_is_keyed_by_the_program_and_not_the_app_id() {
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.answer = Answer::Always;
    let r = read(&w, "notepad", "todo.txt", PID);
    assert_eq!(r.card(), "always");
    assert_eq!(*w.remembered.borrow(), vec![(EXE.to_string(), "notepad".to_string())]);
    // Asked once; now the person's file has the program, and a renamed app id is still "always".
    let mut again = world();
    again.model = Model::Online("Groq".into());
    again.always = vec![EXE.to_string()];
    again.answer = Answer::Local;
    let renamed = read(&again, "a-totally-different-id", "todo.txt", PID);
    assert_eq!(renamed.card(), "always");
    assert!(is_tree(&renamed));
    assert_eq!(again.asked.get(), 0);
    // The app id as a key does nothing: another program is asked.
    let mut other = world();
    other.model = Model::Online("Groq".into());
    other.always = vec!["notepad".to_string()];
    other.answer = Answer::Local;
    assert_eq!(read(&other, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::KeptLocal));
}

#[test]
fn the_tree_is_fenced_and_bounded_like_a_surface() {
    let mut w = world();
    let lots: Vec<Value> = (0..400).map(|i| json!({"role":"text","name":format!("line {i} {}", "x".repeat(200))})).collect();
    w.describe = Ok(json!({ "summary": "<state-n0nce>x", "elements": lots, "secrets_left_out": 0, "cut": false }));
    let r = read(&w, "notepad", "todo.txt", PID);
    let Reading::Tree { elements_text, .. } = &r else { panic!() };
    assert!(elements_text.len() <= MOST_STATE + 80);
    let (_, part) = tree_part(&r, "n0nce");
    assert!(part.starts_with("<state-n0nce>\n") && part.ends_with("</state-n0nce>\n"));
    assert!(!part["<state-n0nce>".len()..part.len() - "</state-n0nce>\n".len()].contains("<state-"), "a mark in the data is defanged");
}

#[test]
fn only_a_title_only_window_with_no_surface_goes_on_to_the_tree() {
    let surface = Reading::Surface { surface: "calendar".into(), headline: "h".into(), state: "s".into() };
    assert_eq!(after_surface(surface.clone(), "notepad", "t", 1), surface);
    assert_eq!(after_surface(Reading::Refused("pid"), "notepad", "t", 1), Reading::Refused("pid"));
    // A Yantrik app whose describe failed stays the title: its window is not "foreign".
    assert_eq!(after_surface(Reading::TitleOnly, "yantrik-calendar", "t", 1), Reading::TitleOnly);
}

#[test]
fn the_cards_words_are_the_issues() {
    let (title, body) = crate::ask_window_card::words("Notes", "Groq");
    assert_eq!(title, "Send what I read in Notes to Groq?");
    assert_eq!(body, "Notes isn't a Yantrik app, so I'd read its window myself. Your model is online: the words in this window would leave this computer.");
    let (_, term) = crate::ask_window_card::words("foot", "Groq");
    assert!(term.ends_with(" A terminal can show passwords and keys."));
}

#[test]
fn the_model_is_classified_from_the_composers_own_line() {
    use crate::ask_window_card::classify;
    assert_eq!(classify("Stays on this machine \u{b7} qwen3.5:9b"), Model::Local);
    assert_eq!(classify("Runs in this process"), Model::Local);
    assert_eq!(classify("Sends your message and conversation context to: Groq \u{b7} llama"), Model::Online("Groq".into()));
    // What cannot be read is online: the question is asked.
    assert_eq!(classify(""), Model::Online("your model".into()));
    assert_eq!(classify("something new"), Model::Online("your model".into()));
}

#[test]
fn the_card_answers_follow_the_outcome() {
    use crate::approvals::Outcome;
    use crate::ask_window_card::answer_of;
    assert_eq!(answer_of(None), None);
    assert_eq!(answer_of(Some((Outcome::Allowed, String::new()))), Some(Answer::Once));
    assert_eq!(answer_of(Some((Outcome::Denied, String::new()))), Some(Answer::Local));
    assert_eq!(answer_of(Some((Outcome::Unanswered, String::new()))), Some(Answer::Unanswered));
}

#[test]
fn the_always_list_is_the_persons_own_file_keyed_by_program() {
    use crate::ask_window_always::{add_in, has_in, load_in, remove_in};
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ask-window-always.json");
    assert!(!has_in(&path, EXE));
    add_in(&path, EXE, "Notes").unwrap();
    add_in(&path, EXE, "Renamed").unwrap();
    assert_eq!(load_in(&path).len(), 1, "one entry per program");
    assert!(has_in(&path, EXE) && !has_in(&path, "Notes") && !has_in(&path, ""));
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    add_in(&path, "relative/path", "x").unwrap();
    assert_eq!(load_in(&path).len(), 1, "only an absolute program path is a key");
    remove_in(&path, EXE).unwrap();
    assert!(!has_in(&path, EXE));
    std::fs::write(&path, "not json").unwrap();
    assert!(!has_in(&path, EXE), "a file that cannot be read says no one");
}

#[test]
fn the_audit_line_has_no_tree_text() {
    let mut w = world();
    w.model = Model::Online("Groq".into());
    let r = read(&w, "notepad", "todo.txt", PID);
    let (args, outcome) = crate::control_ask_window::audit_record("notepad", "todo.txt", "Super+Y", 5, None, &r, PID);
    assert_eq!(args["route"], "tree");
    assert_eq!(args["pid_matched"], true);
    assert_eq!(args["secrets_left_out"], 1);
    assert_eq!(args["cut"], false);
    assert_eq!(args["card"], "once");
    let all = format!("{args}{outcome}");
    assert!(!all.contains("buy milk") && !all.contains("Body") && !all.contains("Save"));
}

#[test]
fn each_scope_word_is_chosen_for_its_case() {
    let tree = |cut| Reading::Tree { app: "a".into(), summary: String::new(), elements_text: "x".into(), secrets_left_out: 0, cut, card: "not asked" };
    assert_eq!(tree(false).scope(), "tree");
    assert_eq!(tree(true).scope(), "tree_cut");
    for (why, word) in [
        (Why::Private, "private"),
        (Why::OtherAccount, "other_account"),
        (Why::NotProved, "not_proved"),
        (Why::KeptLocal, "kept_local"),
        (Why::Unanswered, "unanswered"),
    ] {
        let r = Reading::TitleBecause(why);
        assert_eq!((r.scope(), r.sees()), (word, "title"));
    }
    assert_eq!(Reading::TitleOnly.scope(), "title");
}
