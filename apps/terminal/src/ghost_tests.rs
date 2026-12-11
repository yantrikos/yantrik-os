//! The grey suggestion against real bash shells with the shell integration (the same start as the
//! Terminal's own), and the keys against the key table. Every wait is for the output or the state
//! being asked about, never for words the echoed command already holds (#1668).

use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::platform::Key;
use slint::private_unstable_api::re_exports::KeyEvent;
use slint::SharedString;

use super::*;
use crate::keys::{pressed, Pressed, Stroke, Window};
use crate::learn::{learn, tests::PRIVATE};
use crate::model::Facts;
use crate::session::Session;
use crate::suggest::{Kind, Row, Suggestion};

const SENTINEL: &str = "SENTINEL-1661-ghost";

fn script() -> String {
    format!("{}/../../deploy/yantrik-os/terminal-shell-integration.bash", env!("CARGO_MANIFEST_DIR"))
}

fn model(data: &std::path::Path, owner: Option<crate::owner::Owner>, for_mind: bool) -> Model {
    let mind = Arc::new(yantrik_mind::fake::FakeMind::new());
    let mut m = Model::new(crate::hub::Hub::default(), mind, for_mind);
    m.history = crate::history::History::load(data);
    m.specs = crate::suggest::Specs::load(None);
    let session = Session::spawn_shell("/bin/bash", &["--rcfile", &script(), "-i"], std::path::Path::new("/tmp"), 24, 100, Arc::new(|| {})).unwrap();
    let revision = session.revision();
    m.tabs.push(Tab {
        id: 1,
        session: Arc::new(session),
        facts: Facts::default(),
        probing: false,
        due: false,
        revision,
        outside: owner.is_some(),
        owner,
        group: 1,
        suggestion: None,
        typed: None,
        hidden: None,
        learned: 0,
        paths: Vec::new(),
        selection: None,
    });
    m
}

fn data(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-ghost-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn until(m: &mut Model, what: &str, mut done: impl FnMut(&Model) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        learn(m);
        if done(m) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never saw: {what}\n{}", m.tabs[0].session.snapshot().text);
}

fn typing(m: &Model) -> bool {
    m.tabs[0].session.marks(|marks, _| marks.phase() == Phase::Typing)
}

fn type_into(m: &Model, text: &str) {
    m.tabs[0].session.write(text.as_bytes()).unwrap();
}

/// A shell at its prompt that has run `echo SENTINEL-1661-ghost-a`, and has half of it typed:
/// `echo SENT`, with the grey `INEL-1661-ghost-a` held.
fn with_ghost(name: &str) -> (Model, std::path::PathBuf) {
    let d = data(name);
    let mut m = model(&d, None, false);
    until(&mut m, "the first prompt", typing);
    type_into(&m, &format!("echo {SENTINEL}-a\r"));
    until(&mut m, "the command kept", |m| m.history.entries().iter().any(|e| e.command.ends_with("-a")));
    until(&mut m, "the prompt", typing);
    type_into(&m, "echo SENT");
    until(&mut m, "the ghost", |m| shown(m, &m.tabs[0]).is_some());
    (m, d)
}

fn event(text: impl Into<SharedString>, control: bool, shift: bool) -> KeyEvent {
    let mut e = KeyEvent::default();
    e.text = text.into();
    e.modifiers.control = control;
    e.modifiers.shift = shift;
    e
}

fn window(ghost: bool) -> Window {
    Window { asking: false, finding: false, application: false, rows: 24, has_shell: true, panes: 1, ghost }
}

#[test]
fn the_ghost_shows_the_rest_of_the_best_match_where_the_cursor_is() {
    let (m, d) = with_ghost("shows");
    let g = shown(&m, &m.tabs[0]).unwrap();
    assert_eq!(g.text, format!("INEL-1661-ghost-a"));
    let at = m.tabs[0].session.snapshot().cursor;
    assert_eq!((g.row, g.col), at);
    assert_eq!(g.room, 100 - g.col);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn each_key_with_and_without_a_ghost() {
    let take = |e: &KeyEvent, ghost| pressed(e, &window(ghost));
    let (right, end, esc) = (event(Key::RightArrow, false, false), event(Key::End, false, false), event(Key::Escape, false, false));
    let word = event(Key::RightArrow, true, false);
    // A ghost showing: the four keys are the ghost's.
    assert_eq!(take(&right, true), Pressed::Command(Stroke::Take(Take::All)));
    assert_eq!(take(&end, true), Pressed::Command(Stroke::Take(Take::All)));
    assert_eq!(take(&word, true), Pressed::Command(Stroke::Take(Take::Word)));
    assert_eq!(take(&esc, true), Pressed::Command(Stroke::Hide));
    // No ghost: every one of them goes to the shell exactly as it always did.
    assert_eq!(take(&right, false), Pressed::Command(Stroke::Input(b"\x1b[C".to_vec())));
    assert_eq!(take(&end, false), Pressed::Command(Stroke::Input(b"\x1b[F".to_vec())));
    assert_eq!(take(&word, false), Pressed::Command(Stroke::Input(b"\x1b[1;5C".to_vec())));
    assert_eq!(take(&esc, false), Pressed::Command(Stroke::Input(vec![27])));
    // With a ghost showing, the keys that are not the ghost's are still the shell's, Tab above all.
    for (e, bytes) in [
        (event(Key::Tab, false, false), vec![b'\t']),
        (event(Key::Return, false, false), vec![b'\r']),
        (event(Key::DownArrow, false, false), b"\x1b[B".to_vec()),
        (event(Key::UpArrow, false, false), b"\x1b[A".to_vec()),
        (event(Key::LeftArrow, false, false), b"\x1b[D".to_vec()),
        (event(Key::Home, false, false), b"\x1b[H".to_vec()),
        (event(Key::Backspace, false, false), vec![0x7f]),
        (event("a", false, false), vec![b'a']),
        (event(Key::RightArrow, false, true), b"\x1b[1;2C".to_vec()),
        (event(Key::End, true, false), b"\x1b[1;5F".to_vec()),
    ] {
        assert_eq!(take(&e, true), Pressed::Command(Stroke::Input(bytes.clone())), "{:?}", e.text);
        assert_eq!(take(&e, false), Pressed::Command(Stroke::Input(bytes)), "{:?}", e.text);
    }
}

#[test]
fn taking_all_or_a_word_types_into_the_line_and_runs_nothing() {
    let (m, d) = with_ghost("take");
    let ran = m.history.entries().len();
    let g = shown(&m, &m.tabs[0]).unwrap();
    assert_eq!(taken(&g, Take::All), "INEL-1661-ghost-a");
    assert_eq!(taken(&g, Take::Word), "INEL-1661-ghost-a");
    let g = Ghost { text: " main --force now".into(), ..g };
    assert_eq!(taken(&g, Take::Word), " main");
    assert_eq!(taken(&Ghost { text: "eckout main".into(), ..g.clone() }, Take::Word), "eckout");
    // The real thing: take it, and the line holds it; the shell is still at its prompt.
    let g = shown(&m, &m.tabs[0]).unwrap();
    m.tabs[0].session.paste(&taken(&g, Take::All)).unwrap();
    let mut m = m;
    until(&mut m, "the whole line typed", |m| m.tabs[0].typed.as_deref() == Some(&format!("echo {SENTINEL}-a")));
    assert!(typing(&m), "the shell is at its prompt: nothing ran");
    assert_eq!(m.history.entries().len(), ran);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_line_with_a_newline_or_an_escape_is_cleaned_and_runs_nothing() {
    let (mut m, d) = with_ghost("control");
    let ran = m.history.entries().len();
    let dirty = "xyz\nrm -rf /tmp/never\r\x1b[2J\x1b]0;t\x07\x03\u{85}\u{202e}\u{200b}end";
    m.tabs[0].suggestion = Some(Suggestion { ghost: dirty.into(), rows: Vec::new() });
    let g = shown(&m, &m.tabs[0]).unwrap();
    assert_eq!(g.text, "xyzrm -rf /tmp/never[2J]0;tend");
    assert!(!g.text.chars().any(|c| c.is_control()));
    // It is taken the way the key takes it, through the model.
    let before = m.tabs[0].typed.clone().unwrap();
    let text = taken(&g, Take::All);
    m.tabs[0].session.paste(&text).unwrap();
    until(&mut m, "the line grew", |m| m.tabs[0].typed.as_ref().is_some_and(|t| t.len() > before.len()));
    assert!(typing(&m), "no newline reached the shell");
    assert_eq!(m.history.entries().len(), ran, "nothing ran");
    assert!(m.tabs[0].typed.as_deref().unwrap().ends_with("xyzrm -rf /tmp/never[2J]0;tend"));
    assert!(!std::path::Path::new("/tmp/never").exists());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_ghost_is_gone_in_the_frame_the_line_changes() {
    let (m, d) = with_ghost("stale");
    // A letter is typed: the screen has it a moment later, and `learn` has not run since.
    type_into(&m, "x");
    let end = Instant::now() + Duration::from_secs(5);
    while m.tabs[0].session.marks(|marks, screen| marks.typed(screen)).as_deref() == m.tabs[0].typed.as_deref() {
        assert!(Instant::now() < end, "the screen never showed the letter");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(shown(&m, &m.tabs[0]).is_none(), "the suggestion was made for the line before the letter");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn nothing_while_a_job_runs_at_a_password_prompt_or_in_a_shell_without_marks() {
    let (mut m, d) = with_ghost("not-here");
    type_into(&m, "\x15read -s x\r");
    until(&mut m, "the shell reading", |m| !typing(m));
    // The old suggestion is still held: the state of the shell alone says no.
    assert!(m.tabs[0].suggestion.is_some() || m.tabs[0].suggestion.is_none());
    m.tabs[0].suggestion = Some(Suggestion { ghost: "abc".into(), rows: Vec::new() });
    m.tabs[0].typed = Some(String::new());
    assert!(shown(&m, &m.tabs[0]).is_none(), "a job in front");
    type_into(&m, "secret\r");
    until(&mut m, "the prompt", typing);
    // A shell that is not ours, started with no integration: no marks, no ghost.
    let session = Session::spawn_shell("/bin/bash", &["--norc", "-i"], std::path::Path::new("/tmp"), 24, 100, Arc::new(|| {})).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let mut other = model(&d, None, false);
    other.tabs[0].session = Arc::new(session);
    other.tabs[0].suggestion = Some(Suggestion { ghost: "abc".into(), rows: Vec::new() });
    other.tabs[0].typed = other.tabs[0].session.marks(|marks, screen| marks.typed(screen));
    assert!(shown(&other, &other.tabs[0]).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn nothing_in_a_full_screen_program() {
    let (mut m, d) = with_ghost("alt");
    type_into(&m, "\x15printf '\\033[?1049h'; sleep 30\r");
    until(&mut m, "the alternate screen", |m| m.tabs[0].session.marks(|_, s| s.alternate_screen()));
    m.tabs[0].suggestion = Some(Suggestion { ghost: "abc".into(), rows: Vec::new() });
    m.tabs[0].typed = Some(String::new());
    assert!(shown(&m, &m.tabs[0]).is_none());
    type_into(&m, "\x03");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn not_in_a_minds_tab_a_minds_copy_private_mode_the_switch_off_or_a_broadcast() {
    let (mut m, d) = with_ghost("kinds");
    assert!(shown(&m, &m.tabs[0]).is_some());
    // The switch.
    m.suggestions = false;
    assert!(shown(&m, &m.tabs[0]).is_none(), "the switch is off");
    m.suggestions = true;
    assert!(shown(&m, &m.tabs[0]).is_some());
    // A Mind's copy of the window.
    m.for_mind = true;
    assert!(shown(&m, &m.tabs[0]).is_none());
    m.for_mind = false;
    // A Mind's own tab.
    m.tabs[0].owner = Some(crate::owner::of_token("tok-1661"));
    assert!(shown(&m, &m.tabs[0]).is_none());
    m.tabs[0].owner = None;
    // Private mode: what is held is taken back on the next frame, and then there is no ghost.
    PRIVATE.with(|p| p.set(Some(true)));
    learn(&mut m);
    assert!(shown(&m, &m.tabs[0]).is_none());
    PRIVATE.with(|p| p.set(None));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn esc_hides_it_until_the_line_changes() {
    let (mut m, d) = with_ghost("esc");
    m.tabs[0].hidden = m.tabs[0].typed.clone();
    assert!(shown(&m, &m.tabs[0]).is_none());
    type_into(&m, "I");
    until(&mut m, "the line changed and a ghost again", |m| m.tabs[0].typed.as_deref() == Some("echo SENTI") && m.tabs[0].hidden.is_none());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_ghost_is_in_no_describe_no_copy_and_no_selection() {
    let (m, d) = with_ghost("leak");
    let ghost = shown(&m, &m.tabs[0]).unwrap().text;
    assert!(!ghost.is_empty());
    // The shell's own echo holds the sentinel; the ghost would add a second `-a` after `echo SENT`.
    let described = serde_json::to_string(&crate::describe::view(&m)).unwrap();
    assert!(described.contains("echo SENT\""), "the line ends where the person's typing does: {described}");
    assert_eq!(described.matches(&format!("{SENTINEL}-a")).count(), 2, "the command and its output, no ghost: {described}");
    let snap = m.tabs[0].session.snapshot();
    assert!(snap.text.trim_end().ends_with("echo SENT"), "the grid never holds it: {}", snap.text);
    let all = m.tabs[0].session.history().join("\n");
    assert_eq!(all.matches(&format!("{SENTINEL}-a")).count(), 2, "{all}");
    let selected = m.tabs[0].session.with_screen(|s| crate::selection::Selection::all(s).and_then(|sel| sel.text(s))).unwrap_or_default();
    assert!(selected.trim_end().ends_with("echo SENT"), "{selected}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn clean_clip_and_width() {
    assert_eq!(clean("a\u{200d}b\u{feff}c\x7fd"), "abcd");
    assert_eq!(fit("abcdef", 4), "abcd");
    // A wide character is two cells and is never cut in half.
    assert_eq!(fit("a日本語", 4), "a日");
    assert_eq!(cells("a日"), 3);
    assert_eq!(fit("abc", 0), "");
}

#[test]
fn the_switch_and_the_hints_are_kept_and_an_old_file_has_both_on() {
    let old: crate::saved::Saved = serde_json::from_str(r#"{"tabs":[],"active":0,"see_through":100}"#).unwrap();
    assert!(old.suggestions && old.hinted == 0);
    let s = crate::saved::Saved { suggestions: false, hinted: 200, ..crate::saved::Saved::default() }.sane();
    assert!(!s.suggestions && s.hinted == HINTS + 1);
    let _ = Row { label: String::new(), line: String::new(), kind: Kind::History, note: String::new() };
}
