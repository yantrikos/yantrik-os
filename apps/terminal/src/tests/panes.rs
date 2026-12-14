//! Panes (#1563): layouts, focus, zoom, sizes, "Type in all panes", a Mind's panes, the 32-session
//! limit and the layout coming back. Every pane is a real shell on its own PTY.

use std::time::Duration;

use serde_json::json;
use slint::Model as _;
use yantrik_app::{App, Paths};
use yantrik_testing::TestApp;

use super::{environment, folder, open, Fixture, PROMPT};
use crate::command::{Command, Do};
use crate::keys::{self, Pressed, Stroke};
use crate::layout::{Way, MAX_PANES};
use crate::model::MAX_TABS;
use crate::update::panes::{AT_MOST, MIND_CLOSES_NONE, NOT_YOUR_PANE, SESSIONS_FULL};
use crate::Terminal;

impl Fixture {
    fn panes(&self) -> usize {
        self.app.model(|m| m.pane_count())
    }

    /// Each pane's screen, in pane order.
    pub(super) fn screens(&self) -> Vec<String> {
        self.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.session.snapshot().text).collect()).unwrap_or_default())
    }

    fn focus(&self) -> usize {
        self.app.model(|m| m.active_group().map_or(0, |g| g.focus_index()))
    }

    /// `n` panes in the tab in front, each at a prompt.
    fn layout(&self, n: usize) {
        self.act("set_layout", json!({ "panes": n })).unwrap();
        self.until(&format!("{n} panes at a prompt"), |f| f.panes() == n && f.screens().iter().all(|s| s.contains(PROMPT)));
    }

    fn do_(&self, d: Do) {
        self.app.run(Command::Do(d));
        self.quiet();
    }

    fn go_to(&self, pane: usize) {
        self.app.run(Command::FocusAt(pane as i32));
        self.quiet();
        assert_eq!(self.focus(), pane);
    }

    fn pids_of_panes(&self) -> Vec<u32> {
        self.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.session.pid()).collect()).unwrap_or_default())
    }

    /// The panes as the window was told to draw them: (x, y, w, h, edge).
    fn drawn(&self) -> Vec<(f32, f32, f32, f32, i32)> {
        self.app.ui(|ui| ui.get_panes().iter().map(|p| (p.x, p.y, p.w, p.h, p.edge)).collect())
    }
}

#[test]
fn each_layout_opens_that_many_shells_each_with_a_prompt() {
    let f = open();
    assert_eq!(f.panes(), 1);
    for n in [2, 3, 4, 5, 6, 1, 4] {
        f.layout(n);
        assert_eq!(f.drawn().len(), n, "the window draws {n} panes");
        assert_eq!(f.app.ui(|ui| ui.get_layout_count()), n as i32);
        assert_eq!(f.tabs(), n, "every pane is a session");
        assert_eq!(f.state()["tabs"], json!(1), "and still one tab of the window");
        assert_eq!(f.state()["sessions"], json!(n));
    }
}

#[test]
fn the_layout_buttons_are_the_pickers_ids() {
    let f = open();
    f.app.ui(|ui| ui.invoke_action("layout-4".into()));
    f.until("four panes", |f| f.panes() == 4 && f.screens().iter().all(|s| s.contains(PROMPT)));
    assert_eq!(crate::command::Do::of("layout-6"), Some(Do::Layout(6)));
    assert_eq!(crate::command::Do::of("layout-7"), None);
    assert_eq!(crate::command::Do::of("layout-0"), None);
}

#[test]
fn more_panes_keeps_the_existing_ones_and_opens_fresh_shells_in_the_current_folder() {
    let f = open();
    let dir = folder(&f.paths, "grow here");
    f.act("open_directory", json!({ "directory": dir.display().to_string() })).unwrap();
    f.layout(2);
    let before = f.pids_of_panes();
    f.layout(4);
    let after = f.pids_of_panes();
    assert_eq!(&after[..2], &before[..], "the first two are the same shells");
    let dirs = f.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.facts.cwd.clone()).collect::<Vec<_>>()).unwrap());
    assert!(dirs.iter().all(|d| *d == dir), "every new shell opened in {dir:?}, got {dirs:?}");
}

#[test]
fn the_layout_that_is_already_there_changes_nothing() {
    let f = open();
    f.layout(3);
    let pids = f.pids_of_panes();
    f.act("set_layout", json!({ "panes": 3 })).unwrap();
    assert_eq!(f.pids_of_panes(), pids);
    for bad in [0, 7] {
        let why = f.act("set_layout", json!({ "panes": bad })).unwrap_err();
        assert!(why.contains("1 to 6"), "{why}");
    }
    assert_eq!(f.act("set_layout", json!({ "panes": 2, "tab": 5 })).unwrap_err(), "There is no tab 5: the tabs are numbered from 0 to 0.");
}

#[test]
fn fewer_panes_asks_first_when_a_closed_one_has_a_job_running() {
    let f = open();
    f.layout(3);
    f.go_to(2);
    f.start_job("sleep 30");
    f.go_to(0);
    f.app.run(Command::Do(Do::Layout(2)));
    f.until("the question", |f| f.app.model(|m| m.asking()));
    assert_eq!(f.panes(), 3, "nothing closed yet");
    assert_eq!(f.app.ui(|ui| ui.get_close_heading().to_string()), "Close these panes?");
    assert!(f.app.ui(|ui| ui.get_close_said().to_string()).contains("one pane"));
    f.do_(Do::CancelClose);
    assert_eq!(f.panes(), 3, "kept");
    f.app.run(Command::Do(Do::Layout(2)));
    f.until("the question again", |f| f.app.model(|m| m.asking()));
    f.do_(Do::ConfirmClose);
    f.until("two panes", |f| f.panes() == 2);
    // A pane with nothing running goes without a question.
    f.app.run(Command::Do(Do::Layout(1)));
    f.until("one pane", |f| f.panes() == 1);
    assert!(!f.app.model(|m| m.asking()));
}

#[test]
fn closing_a_pane_closes_the_tab_when_it_is_the_last_one() {
    let f = open();
    f.layout(2);
    f.go_to(1);
    f.do_(Do::ClosePane);
    f.until("one pane", |f| f.panes() == 1);
    assert_eq!(f.focus(), 0);
    f.do_(Do::ClosePane);
    f.until("no tab", |f| f.tabs() == 0);
    assert_eq!(f.state()["tabs"], json!(0));
}

#[test]
fn closing_a_tab_with_panes_asks_once_for_all_of_them() {
    let f = open();
    f.layout(3);
    f.go_to(1);
    f.start_job("sleep 30");
    f.app.run(Command::CloseTab(0));
    f.until("the question", |f| f.app.model(|m| m.asking()));
    f.do_(Do::ConfirmClose);
    f.until("no tab", |f| f.tabs() == 0);
}

#[test]
fn focus_moves_by_direction_and_stops_at_the_edge() {
    let f = open();
    f.layout(4);
    assert_eq!(f.focus(), 0);
    f.do_(Do::Focus(Way::Right));
    assert_eq!(f.focus(), 1);
    f.do_(Do::Focus(Way::Down));
    assert_eq!(f.focus(), 3);
    f.do_(Do::Focus(Way::Left));
    assert_eq!(f.focus(), 2);
    f.do_(Do::Focus(Way::Left));
    assert_eq!(f.focus(), 2, "nothing further left");
    f.do_(Do::Focus(Way::Up));
    assert_eq!(f.focus(), 0);
    // The shell the keyboard is in is the focused pane's, so what is typed goes there.
    f.type_until("echo ONLY_HERE\r", "ONLY_HERE");
    let screens = f.screens();
    assert!(screens[0].contains("ONLY_HERE") && screens[1..].iter().all(|s| !s.contains("ONLY_HERE")));
}

#[test]
fn a_click_and_focus_pane_move_the_keyboard_and_the_edge_follows() {
    let f = open();
    f.layout(3);
    assert!(f.drawn().iter().enumerate().all(|(i, p)| p.4 == i32::from(i == 0)), "the accent edge is on the focused pane only");
    f.app.ui(|ui| ui.invoke_pane_clicked(2));
    f.quiet();
    assert_eq!(f.focus(), 2);
    assert!(f.drawn().iter().enumerate().all(|(i, p)| p.4 == i32::from(i == 2)));
    f.act("focus_pane", json!({ "pane": 1 })).unwrap();
    assert_eq!(f.focus(), 1);
    assert!(f.act("focus_pane", json!({ "pane": 9 })).unwrap_err().contains("panes 0 to 2"));
}

#[test]
fn the_keys_are_the_ones_the_help_lists() {
    use slint::platform::Key;
    use slint::private_unstable_api::re_exports::KeyEvent;
    let key = |text: slint::SharedString, ctrl: bool, shift: bool, alt: bool| {
        let mut e = KeyEvent::default();
        e.text = text.into();
        e.modifiers.control = ctrl;
        e.modifiers.shift = shift;
        e.modifiers.alt = alt;
        e
    };
    let window = |panes| keys::Window { asking: false, finding: false, application: false, rows: 24, has_shell: true, panes, ghost: false };
    let stroke = |e: &KeyEvent, panes| keys::shortcut(e, &window(panes));
    let do_ = |d| Some(Pressed::Command(Stroke::Do(d)));
    assert_eq!(stroke(&key("d".into(), true, true, false), 1), do_(Do::SplitRight));
    assert_eq!(stroke(&key("e".into(), true, true, false), 1), do_(Do::SplitDown));
    assert_eq!(stroke(&key("w".into(), true, true, false), 2), do_(Do::Close));
    assert_eq!(stroke(&key(Key::Return.into(), true, true, false), 2), do_(Do::ZoomPane));
    assert_eq!(stroke(&key("+".into(), true, true, false), 3), do_(Do::Equalize));
    assert_eq!(stroke(&key("=".into(), true, true, false), 3), do_(Do::Equalize));
    assert_eq!(stroke(&key("+".into(), true, true, false), 1), do_(Do::ZoomIn), "larger text, with one pane, as it was");
    for (k, way) in [(Key::LeftArrow, Way::Left), (Key::RightArrow, Way::Right), (Key::UpArrow, Way::Up), (Key::DownArrow, Way::Down)] {
        let e = key(k.into(), false, false, true);
        assert_eq!(stroke(&e, 4), do_(Do::Focus(way)));
        assert_eq!(stroke(&e, 1), None, "with one pane Alt and an arrow go to the shell as they did");
    }
}

#[test]
fn zoom_fills_the_window_with_the_focused_pane_and_back() {
    let f = open();
    f.do_(Do::ZoomPane);
    assert!(f.notice().contains("one pane"), "nothing to zoom in a tab of one");
    assert!(!f.app.model(|m| m.active_group().unwrap().zoomed));
    f.layout(4);
    f.go_to(3);
    f.do_(Do::ZoomPane);
    let drawn = f.drawn();
    assert_eq!(drawn[3], (0.0, 0.0, 1.0, 1.0, 1), "the focused pane is the whole window");
    assert!(drawn[..3].iter().all(|p| p.2 == 0.0 || p.3 == 0.0), "the others wait behind it");
    assert_eq!(f.app.ui(|ui| ui.get_dividers().row_count()), 0, "no dividers while zoomed");
    assert!(f.app.ui(|ui| ui.get_zoomed()));
    // Moving focus keeps the zoom with it.
    f.do_(Do::Focus(Way::Left));
    assert_eq!(f.focus(), 2);
    f.do_(Do::ZoomPane);
    let drawn = f.drawn();
    assert_eq!((drawn[0].2, drawn[0].3), (0.5, 0.5), "back to the layout");
    assert_eq!(f.app.ui(|ui| ui.get_dividers().row_count()), 3);
}

#[test]
fn dividers_resize_and_equal_sizes_restore() {
    let f = open();
    f.layout(2);
    f.app.run(Command::Divider(0, 0.2));
    f.quiet();
    let drawn = f.drawn();
    assert!((drawn[0].2 - 0.7).abs() < 1e-4 && (drawn[1].2 - 0.3).abs() < 1e-4, "{drawn:?}");
    assert!((drawn[1].0 - 0.7).abs() < 1e-4);
    f.app.run(Command::Divider(0, 9.0));
    f.quiet();
    assert!(f.drawn()[1].2 >= 0.12 - 1e-4, "a pane never goes below its least share");
    f.app.run(Command::Divider(7, 0.1));
    f.quiet();
    f.do_(Do::Equalize);
    let drawn = f.drawn();
    assert_eq!((drawn[0].2, drawn[1].2), (0.5, 0.5));
}

#[test]
fn every_pane_is_told_how_much_room_it_has() {
    let f = open();
    f.layout(2);
    f.app.run(Command::Canvas { width: 1000.0, height: 600.0, cell_width: 8.0, cell_height: 20.0 });
    f.quiet();
    let sizes: Vec<_> = f.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.session.geometry().1).collect::<Vec<_>>()).unwrap());
    assert_eq!(sizes, vec![(28, 60), (28, 60)]);
    f.app.run(Command::Divider(0, 0.2));
    f.quiet();
    let sizes: Vec<_> = f.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.session.geometry().1).collect::<Vec<_>>()).unwrap());
    assert_eq!(sizes, vec![(28, 85), (28, 35)]);
}

#[test]
fn find_acts_on_the_focused_pane() {
    let f = open();
    f.layout(2);
    f.go_to(1);
    f.type_until("echo NEEDLE_IN_ONE\r", "NEEDLE_IN_ONE");
    f.app.run(Command::Search("NEEDLE_IN_ONE".into()));
    f.quiet();
    assert!(f.app.model(|m| !m.matches.is_empty()), "found in the focused pane");
    f.go_to(0);
    assert!(f.app.model(|m| m.matches.is_empty() && m.query.is_empty()), "what belonged to the other pane is dropped");
    f.app.run(Command::Search("NEEDLE_IN_ONE".into()));
    f.quiet();
    assert!(f.app.model(|m| m.matches.is_empty()), "the other pane does not have it");
}

#[test]
fn typing_in_all_panes_reaches_every_pane_of_the_persons_and_shows_it() {
    let f = open();
    f.do_(Do::Broadcast);
    assert!(f.notice().contains("two or more panes"), "needs panes to type into");
    f.layout(4);
    f.do_(Do::Broadcast);
    assert!(f.app.ui(|ui| ui.get_broadcast_on()));
    assert_eq!(f.app.ui(|ui| ui.get_broadcast_count()), 4, "\"Typing into 4 panes\"");
    assert!(f.drawn().iter().all(|p| p.4 == 2), "every pane has an Ember frame");
    f.app.run(Command::Input(b"echo ALL_SAW_IT\r".to_vec()));
    f.until("every pane shows it", |f| f.screens().iter().all(|s| s.matches("ALL_SAW_IT").count() >= 2));
    f.app.run(Command::Paste("echo PASTED_TO_ALL\r".into()));
    f.until("pasted everywhere", |f| f.screens().iter().all(|s| s.contains("PASTED_TO_ALL")));
    f.do_(Do::Broadcast);
    assert!(!f.app.ui(|ui| ui.get_broadcast_on()));
    assert!(f.drawn().iter().enumerate().all(|(i, p)| p.4 == i32::from(i == 0)));
    f.app.run(Command::Input(b"echo JUST_ONE\r".to_vec()));
    f.until("the focused pane shows it", |f| f.screens()[0].contains("JUST_ONE"));
    f.quiet();
    assert!(f.screens()[1..].iter().all(|s| !s.contains("JUST_ONE")), "and the others do not");
}

#[test]
fn typing_in_all_panes_ends_when_there_are_not_two_panes_left() {
    let f = open();
    f.layout(2);
    f.do_(Do::Broadcast);
    assert!(f.app.ui(|ui| ui.get_broadcast_on()));
    f.app.run(Command::Do(Do::Layout(1)));
    f.until("one pane", |f| f.panes() == 1);
    assert!(!f.app.ui(|ui| ui.get_broadcast_on()));
    assert!(!f.app.model(|m| m.active_group().unwrap().broadcast));
}

#[test]
fn a_minds_pane_is_its_own_and_never_gets_what_the_person_types_to_all() {
    let f = open();
    f.layout(2);
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    f.quiet();
    let (mind, outside) = f.app.model(|m| {
        let g = m.active_group().unwrap();
        let t = m.tab_by_id(g.panes[1]).unwrap();
        (t.owner.is_some(), t.outside)
    });
    assert!(mind && outside, "the new pane is the Mind's, in the outside view");
    assert_eq!(f.focus(), 0, "and the person's keyboard stayed where it was");
    let drawn = f.drawn();
    assert_eq!(drawn.iter().filter(|p| p.4 == 3).count(), 1, "one pane with the gold edge");
    let label = f.app.ui(|ui| ui.get_panes().iter().find(|p| p.edge == 3).map(|p| p.label.to_string()).unwrap());
    assert!(label.starts_with("Mind "), "it carries the Mind's name: {label}");
    assert_eq!(f.state()["layouts"][0]["panes_detail"][1]["owner"], json!(label));
    assert_eq!(f.state()["layouts"][0]["panes_detail"][0]["owner"], json!("person"));
    // The Mind types into its own pane, and only there.
    assert!(f.agent("run", json!({ "command": "echo MINDS_OWN" })).unwrap()["output"].as_str().unwrap().contains("MINDS_OWN"));
    assert!(f.screens()[1].contains("MINDS_OWN") && !f.screens()[0].contains("MINDS_OWN"), "it went to the Mind's pane, not the person's");
    f.agent("focus_pane", json!({ "pane": 1 })).unwrap();
    assert_eq!(f.focus(), 0, "a Mind's focus_pane never moves the person's keyboard");
    // It cannot go to the person's panes, or turn the toggle on.
    assert_eq!(f.agent("focus_pane", json!({ "pane": 0 })).unwrap_err(), NOT_YOUR_PANE);
    f.app.run(Command::FromMind(1, Box::new(Command::Do(Do::Broadcast))));
    f.quiet();
    assert!(!f.app.model(|m| m.active_group().unwrap().broadcast), "a Mind cannot turn on typing in all panes");
    assert!(f.notice().contains("not something a Mind asks"), "{}", f.notice());
    // The person turns it on from a pane of theirs: two panes take it, the Mind's does not.
    f.go_to(0);
    f.do_(Do::Broadcast);
    assert_eq!(f.app.ui(|ui| ui.get_broadcast_count()), 2);
    let edges: Vec<_> = f.drawn().iter().map(|p| p.4).collect();
    assert_eq!(edges, vec![2, 3, 2], "Ember on the person's panes, gold on the Mind's");
    f.app.run(Command::Input(b"echo TO_THE_PERSONS\r".to_vec()));
    f.until("both of the person's show it", |f| [0, 2].iter().all(|&i| f.screens()[i].contains("TO_THE_PERSONS")));
    f.quiet();
    assert!(!f.screens()[1].contains("TO_THE_PERSONS"), "the Mind's pane never receives it");
    // The person typing while in the Mind's pane goes to that pane alone.
    f.go_to(1);
    f.app.run(Command::Input(b"echo ONLY_MINDS\r".to_vec()));
    f.until("the Mind's pane has it", |f| f.screens()[1].contains("ONLY_MINDS"));
    f.quiet();
    assert!(f.screens().iter().enumerate().all(|(i, s)| i == 1 || !s.contains("ONLY_MINDS")));
    // And the Mind never closes a pane through set_layout.
    assert_eq!(f.agent("set_layout", json!({ "panes": 1 })).unwrap_err(), MIND_CLOSES_NONE);
    assert_eq!(f.panes(), 3);
}

#[test]
fn a_mind_cannot_hand_input_to_the_persons_pane_by_asking_for_a_layout() {
    let f = open();
    f.agent("set_layout", json!({ "panes": 3 })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    let owners: Vec<_> = f.app.model(|m| m.panes_of(m.active_group().unwrap()).map(|t| t.owner.is_some()).collect());
    assert_eq!(owners, vec![false, true, true], "the person's pane stays theirs; the new ones are the Mind's");
    assert_eq!(f.focus(), 0, "growing does not take the keyboard");
    // Its input goes to a pane of its own, never the person's, and the keyboard stays put.
    assert!(f.agent("run", json!({ "command": "echo NOT_THE_PERSONS" })).unwrap()["output"].as_str().unwrap().contains("NOT_THE_PERSONS"));
    f.quiet();
    assert!(!f.screens()[0].contains("NOT_THE_PERSONS"));
    f.agent("focus_pane", json!({ "pane": 1 })).unwrap();
    assert_eq!(f.focus(), 0);
    assert!(f.screens()[1].contains("NOT_THE_PERSONS") || f.screens()[2].contains("NOT_THE_PERSONS"));
    assert_eq!(f.agent("focus_pane", json!({ "pane": 0 })).unwrap_err(), NOT_YOUR_PANE);
}

#[test]
fn a_mind_that_splits_while_typing_goes_to_all_panes_takes_nothing_the_person_types() {
    let f = open();
    f.layout(2);
    f.do_(Do::Broadcast);
    f.agent("split_pane", json!({ "direction": "down" })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    f.quiet();
    assert_eq!(f.focus(), 0, "the keyboard is still the person's");
    assert!(f.app.ui(|ui| ui.get_broadcast_on()));
    f.app.run(Command::Input(b"echo SECRET_FOR_PERSONS\r".to_vec()));
    f.until("the person's panes have it", |f| [0, 2].iter().all(|&i| f.screens()[i].contains("SECRET_FOR_PERSONS")));
    f.quiet();
    let mind = f.app.model(|m| m.panes_of(m.active_group().unwrap()).position(|t| t.owner.is_some()).unwrap());
    assert!(!f.screens()[mind].contains("SECRET_FOR_PERSONS"), "the Mind's pane received nothing");
}

#[test]
fn a_line_the_person_is_halfway_through_stays_in_their_pane_when_a_mind_splits() {
    let f = open();
    f.type_until("echo HALF", "echo HALF");
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("two panes", |f| f.panes() == 2);
    f.quiet();
    assert_eq!(f.focus(), 0);
    f.app.run(Command::Input(b"WAY\r".to_vec()));
    f.until("the line finished in their pane", |f| f.screens()[0].contains("HALFWAY"));
    f.quiet();
    assert!(!f.screens()[1].contains("WAY"), "none of it reached the Mind's pane");
}

#[test]
fn a_tab_holds_six_panes_and_the_thirty_two_session_limit_counts_panes() {
    let f = open();
    f.layout(MAX_PANES);
    assert_eq!(f.act("split_pane", json!({ "direction": "right" })).unwrap_err(), AT_MOST);
    f.layout(1);
    f.open_tabs(MAX_TABS - 2);
    assert_eq!(f.tabs(), MAX_TABS - 1);
    // One session is left: one split fits, a layout of three needs two.
    let pids = f.pids();
    assert_eq!(f.act("set_layout", json!({ "panes": 3 })).unwrap_err(), SESSIONS_FULL);
    assert_eq!(f.pids(), pids, "refused whole: no shell was started");
    f.act("split_pane", json!({ "direction": "down" })).unwrap();
    f.until("32 sessions", |f| f.tabs() == MAX_TABS);
    assert_eq!(f.act("split_pane", json!({ "direction": "right" })).unwrap_err(), SESSIONS_FULL);
    assert_eq!(f.act("set_layout", json!({ "panes": 4 })).unwrap_err(), SESSIONS_FULL);
    assert_eq!(f.notice(), SESSIONS_FULL, "and the window says so");
    assert!(SESSIONS_FULL.contains("32 sessions"), "the sentence names the limit");
    f.act("new_tab", json!({})).unwrap_err();
}

#[test]
fn the_layout_and_folders_come_back_and_nothing_else() {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    let (one, two) = (folder(&paths, "alpha"), folder(&paths, "beta"));
    let sizes;
    {
        let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths: paths.clone() };
        f.until("the first shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
        f.layout(3);
        for (pane, dir) in [(1, &one), (2, &two)] {
            f.go_to(pane);
            f.act("run", json!({ "command": format!("cd '{}' && echo SCROLLBACK_{pane}", dir.display()) })).unwrap();
        }
        f.until("the folders seen", |f| f.app.model(|m| m.panes_of(m.active_group().unwrap()).skip(1).map(|t| t.facts.cwd.clone()).collect::<Vec<_>>()) == vec![one.clone(), two.clone()]);
        f.app.run(Command::Divider(0, 0.1));
        f.go_to(1);
        f.quiet();
        sizes = f.app.model(|m| m.active_group().unwrap().sizes.clone());
        f.app.run_writes();
        assert!(f.app.committed_settings().tabs.len() == 1, "kept: {:?}", f.app.committed_settings());
        f.app.run(Command::QuitRequested);
        f.until("the quit settled", |f| f.app.exit_reason().is_some() || f.app.model(|m| m.asking() || m.leaving()));
        if f.app.model(|m| m.asking()) {
            f.do_(Do::ConfirmClose);
        }
        f.app.run_writes();
    }
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    f.until("the layout back", |f| f.panes() == 3 && f.screens().iter().all(|s| s.contains(PROMPT)));
    let dirs = f.app.model(|m| m.panes_of(m.active_group().unwrap()).map(|t| t.facts.cwd.clone()).collect::<Vec<_>>());
    assert_eq!(dirs[1], one);
    assert_eq!(dirs[2], two);
    assert_eq!(f.app.model(|m| m.active_group().unwrap().sizes.clone()), sizes, "the sizes");
    assert_eq!(f.focus(), 1, "and the pane that had the keyboard");
    assert!(f.screens().iter().all(|s| !s.contains("SCROLLBACK")), "no scrollback comes back");
    assert_eq!(f.state()["tabs"], json!(1));
}

#[test]
fn a_window_of_single_tabs_keeps_nothing() {
    let f = open();
    f.open_tabs(2);
    f.app.run_writes();
    assert_eq!(f.app.committed_settings(), crate::saved::Saved::default());
    f.layout(2);
    f.app.run_writes();
    assert_eq!(f.app.committed_settings().tabs.len(), 3, "once any tab is split the whole window is kept");
    f.app.run(Command::Do(Do::Layout(1)));
    f.until("one pane", |f| f.panes() == 1);
    f.app.run_writes();
    assert_eq!(f.app.committed_settings(), crate::saved::Saved::default(), "split no more, kept no more");
}

#[test]
fn a_saved_file_is_not_trusted() {
    use crate::layout::Sizes;
    use crate::saved::{Saved, SavedTab};
    let tab = |n: usize| SavedTab { folders: vec!["/".into(); n], sizes: Sizes::default(), focus: 99 };
    let s = Saved { tabs: vec![tab(0), tab(9), tab(2)], active: 40, ..Saved::default() }.sane();
    assert_eq!(s.tabs.len(), 2, "a tab with no folders goes");
    assert_eq!(s.tabs[0].folders.len(), MAX_PANES, "six panes at most");
    assert_eq!(s.tabs[0].sizes, Sizes::equal(6), "sizes that do not fit are made equal");
    assert_eq!(s.tabs[0].focus, 5);
    assert_eq!(s.active, 1);
    let many = Saved { tabs: (0..20).map(|_| tab(6)).collect(), active: 0, ..Saved::default() }.sane();
    assert!(many.plan().len() <= MAX_TABS, "never more shells than the limit");
}

#[test]
fn a_folder_that_has_gone_does_not_lose_the_layout() {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    let gone = folder(&paths, "soon gone");
    {
        let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths: paths.clone() };
        f.until("a shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
        f.layout(2);
        f.go_to(1);
        f.act("run", json!({ "command": format!("cd '{}'", gone.display()) })).unwrap();
        let want = gone.clone();
        f.until("seen", move |f| f.app.model({ let want = want.clone(); move |m| m.tab().unwrap().facts.cwd == want }));
        f.quiet();
        f.app.run_writes();
    }
    std::fs::remove_dir_all(&gone).unwrap();
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    f.until("both panes", |f| f.panes() == 2 && f.screens().iter().all(|s| s.contains(PROMPT)));
}

/// Not a pass/fail check: what one frame costs on the UI thread with `yes` running in all six
/// panes, headless (no renderer). The renderer's own time is measured on the test VM.
/// `cargo test -p yantrik-terminal six_busy -- --ignored --nocapture`
#[test]
#[ignore]
fn six_busy_panes_cost_of_a_frame() {
    let f = open();
    f.layout(6);
    f.app.run(Command::Canvas { width: 1280.0, height: 700.0, cell_width: 8.4, cell_height: 21.0 });
    for pane in 0..6 {
        f.go_to(pane);
        f.app.run(Command::Input(b"yes\r".to_vec()));
        f.quiet();
    }
    let mut frames = Vec::new();
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < end {
        f.app.advance(Duration::from_millis(20));
        let t = std::time::Instant::now();
        f.app.tick();
        f.app.run_jobs();
        frames.push(t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    frames.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("frames {} median {:.2} ms p95 {:.2} ms max {:.2} ms", frames.len(), ms(frames[frames.len() / 2]), ms(frames[frames.len() * 95 / 100]), ms(*frames.last().unwrap()));
    // Typing in the focused pane while the others print.
    f.go_to(0);
    f.app.run(Command::Input(vec![3]));
    f.quiet();
    let t = std::time::Instant::now();
    f.app.run(Command::Input(b"x".to_vec()));
    f.quiet();
    println!("a key in the focused pane, to applied: {:.2} ms", ms(t.elapsed()));
}

#[test]
fn a_restore_in_progress_holds_its_places_and_its_tabs() {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    {
        let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths: paths.clone() };
        f.until("a shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
        f.layout(6);
        f.act("new_tab", json!({})).unwrap();
        f.layout(6);
        f.open_tabs(MAX_TABS - 13);
        assert_eq!(f.tabs(), MAX_TABS - 1);
        f.act("split_pane", json!({ "direction": "right" })).unwrap();
        f.until("32 sessions", |f| f.tabs() == MAX_TABS);
        f.quiet();
        f.app.run_writes();
        assert_eq!(f.app.committed_settings().tabs.iter().map(|t| t.folders.len()).sum::<usize>(), MAX_TABS);
    }
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    // Asked for while the layout is still being started: refused, because its shells are owed places.
    let asked: Vec<_> = (0..4).map(|_| f.app.act("new_tab", json!({})).unwrap()).collect();
    f.until("every saved shell", |f| f.tabs() == MAX_TABS);
    f.quiet();
    for a in asked {
        assert!(a.settle().is_err(), "no tab was started past the saved layout");
    }
    assert_eq!(f.tabs(), MAX_TABS);
    let counts = f.app.model(|m| m.groups.iter().map(|g| g.panes.len()).collect::<Vec<_>>());
    assert!(counts.iter().all(|&n| n <= MAX_PANES), "{counts:?}");
    assert_eq!(&counts[..2], &[6, 6], "each saved tab came back whole, in its own tab");
}

#[test]
fn a_layout_call_that_has_to_ask_is_told_so_and_closes_only_what_was_checked() {
    let f = open();
    f.layout(3);
    f.go_to(2);
    f.start_job("sleep 30");
    let doomed = f.app.model(|m| m.tab().unwrap().id);
    f.go_to(0);
    let told = f.act("set_layout", json!({ "panes": 2 })).unwrap();
    assert_eq!(told["asking"], json!(true), "{told}");
    assert_eq!(told["panes"], json!(3), "nothing is closed yet, and the answer is this call's own");
    // A pane added while the question is open was never checked.
    f.app.run(Command::Do(Do::SplitRight));
    f.until("a fourth pane", |f| f.panes() == 4);
    f.do_(Do::ConfirmClose);
    f.until("the checked pane gone", |f| f.app.model(move |m| m.tab_by_id(doomed).is_none()));
    assert_eq!(f.panes(), 3, "only the checked pane closed; the new one stayed");
}

#[test]
fn closing_the_focused_pane_never_hands_the_keyboard_to_a_minds_pane() {
    let f = open();
    f.layout(2);
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    f.act("set_layout", json!({ "panes": 4 })).unwrap();
    f.until("four panes", |f| f.panes() == 4);
    // Order: person, Mind, person, person.
    let owners: Vec<bool> = f.app.model(|m| m.panes_of(m.active_group().unwrap()).map(|t| t.owner.is_some()).collect());
    assert_eq!(owners, vec![false, true, false, false]);
    f.go_to(2);
    f.do_(Do::Broadcast);
    assert!(f.app.ui(|ui| ui.get_broadcast_on()));
    f.do_(Do::ClosePane);
    f.until("three panes", |f| f.panes() == 3);
    let (focus_is_mind, broadcast) = f.app.model(|m| {
        let g = m.active_group().unwrap();
        (m.tab_by_id(g.focus).unwrap().owner.is_some(), g.broadcast)
    });
    assert!(!focus_is_mind, "the keyboard went to a pane of the person's");
    assert!(broadcast, "typing in all panes goes on with two of the person's left");
    f.app.run(Command::Input(b"echo AFTER_CLOSE\r".to_vec()));
    f.until("the person's panes have it", |f| f.screens().iter().filter(|s| s.contains("AFTER_CLOSE")).count() >= 2);
    f.quiet();
    assert!(!f.screens()[1].contains("AFTER_CLOSE"), "the Mind's pane received nothing");
}

#[test]
fn the_keyboard_falls_to_a_minds_pane_only_when_no_pane_of_the_persons_is_left() {
    let f = open();
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("two panes", |f| f.panes() == 2);
    f.do_(Do::ClosePane);
    f.until("one pane", |f| f.panes() == 1);
    assert!(f.app.model(|m| m.tab().unwrap().owner.is_some()), "nothing else was left");
    assert!(!f.app.model(|m| m.active_group().unwrap().broadcast));
}

#[test]
fn a_focused_pane_is_marked_beside_ember_and_gold() {
    let f = open();
    f.layout(2);
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    f.go_to(0);
    f.do_(Do::Broadcast);
    let focused = f.app.ui(|ui| ui.get_panes().iter().filter(|p| p.focused).map(|p| p.edge).collect::<Vec<_>>());
    assert_eq!(focused, vec![2], "the focused pane is flagged and Ember");
    f.go_to(1);
    let focused = f.app.ui(|ui| ui.get_panes().iter().filter(|p| p.focused).map(|p| p.edge).collect::<Vec<_>>());
    assert_eq!(focused, vec![3], "the focused Mind's pane is flagged and gold");
}

#[test]
fn a_pane_that_did_not_change_is_not_redrawn() {
    let f = open();
    f.layout(2);
    f.go_to(1);
    let revs = |f: &Fixture| f.app.ui(|ui| ui.get_panes().iter().map(|p| p.rev).collect::<Vec<_>>());
    let before = revs(&f);
    f.type_until("echo ONLY_THE_SECOND\r", "ONLY_THE_SECOND");
    f.quiet();
    let after = revs(&f);
    assert_eq!(before[0], after[0], "the quiet pane's row was left alone");
    assert_ne!(before[1], after[1], "the busy one was redrawn");
}

#[test]
fn a_mind_never_takes_the_keyboard_with_a_tab_either() {
    let f = open();
    f.agent("new_tab", json!({})).unwrap();
    assert!(!f.app.model(|m| m.tab().unwrap().outside), "the person's tab stays in front");
    assert_eq!(f.tabs(), 2);
    let dir = folder(&f.paths, "minds dir");
    f.agent("open_directory", json!({ "directory": dir.display().to_string() })).unwrap();
    assert!(!f.app.model(|m| m.tab().unwrap().outside));
    assert_eq!(f.tabs(), 3);
    assert!(f.agent("run", json!({ "command": "echo LANDS_IN_ITS_TAB" })).unwrap()["output"].as_str().unwrap().contains("LANDS_IN_ITS_TAB"));
    f.quiet();
    assert!(!f.screen().contains("LANDS_IN_ITS_TAB"));
}

#[test]
fn nothing_opens_in_a_tab_while_its_layout_is_still_being_restored() {
    environment();
    let paths = Paths::temporary(Terminal::ID);
    {
        let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths: paths.clone() };
        f.until("a shell", |f| f.tabs() == 1 && f.screen().contains(PROMPT));
        f.layout(3);
        f.act("new_tab", json!({})).unwrap();
        f.layout(2);
        f.quiet();
        f.app.run_writes();
        assert_eq!(f.app.committed_settings().tabs.len(), 2);
    }
    let f = Fixture { app: TestApp::<Terminal>::start_at(paths.clone(), Vec::new()), paths };
    // Under the limit, so a tab is allowed; a layout change or a split is not, until it is whole.
    let split = f.app.act("split_pane", json!({ "direction": "right" })).unwrap();
    let layout = f.app.act("set_layout", json!({ "panes": 6 })).unwrap();
    let open = f.app.act("open_directory", json!({ "directory": "/" })).unwrap();
    let tab = f.app.act("new_tab", json!({})).unwrap();
    f.until("the saved shells", |f| f.tabs() >= 5);
    f.quiet();
    assert_eq!(split.settle().unwrap_err(), crate::update::panes::STILL_STARTING);
    assert_eq!(layout.settle().unwrap_err(), crate::update::panes::STILL_STARTING);
    open.settle().unwrap();
    tab.settle().unwrap();
    f.until("everything landed", |f| f.tabs() == 7);
    let mut counts = f.app.model(|m| m.groups.iter().map(|g| g.panes.len()).collect::<Vec<_>>());
    counts.sort();
    assert_eq!(counts, vec![1, 1, 2, 3], "the saved panes did not join the tabs opened meanwhile");
}

/// The headers as drawn: (header height, folder, running, who) of each pane.
fn headers(f: &Fixture) -> Vec<(f32, String, String, String)> {
    f.app.ui(|ui| ui.get_panes().iter().map(|p| (p.header, p.dir.to_string(), p.running.to_string(), p.who.to_string())).collect())
}

#[test]
fn one_pane_has_no_header_and_two_have_one_each() {
    let f = open();
    assert!(headers(&f).iter().all(|h| h.0 == 0.0 && h.1.is_empty()), "the tab is the header");
    f.layout(2);
    let h = headers(&f);
    assert_eq!(h.len(), 2);
    assert!(h.iter().all(|h| h.0 > 0.0 && !h.1.is_empty() && h.3 == "you"), "{h:?}");
}

#[test]
fn a_header_shows_what_is_running_in_its_pane() {
    let f = open();
    f.layout(2);
    f.go_to(1);
    f.start_job("sleep 30");
    f.until("the command in the header", |f| headers(f)[1].2.contains("sleep"));
    assert!(headers(&f)[0].2.is_empty());
}

#[test]
fn a_pane_closes_from_its_cross() {
    let f = open();
    f.layout(3);
    f.app.run(Command::ClosePaneAt(1));
    f.until("two panes", |f| f.panes() == 2);
}

#[test]
fn a_busy_pane_asks_before_its_cross_closes_it() {
    let f = open();
    f.layout(2);
    f.go_to(1);
    f.start_job("sleep 30");
    f.app.run(Command::ClosePaneAt(1));
    f.until("the question", |f| f.app.model(|m| m.asking()));
    assert_eq!(f.panes(), 2);
    assert_eq!(f.app.ui(|ui| ui.get_close_heading().to_string()), "Close this pane?");
    f.do_(Do::ConfirmClose);
    f.until("one pane", |f| f.panes() == 1);
}

#[test]
fn closing_the_second_pane_leaves_one_with_no_header() {
    let f = open();
    f.layout(2);
    f.app.run(Command::ClosePaneAt(1));
    f.until("one pane", |f| f.panes() == 1);
    assert!(headers(&f).iter().all(|h| h.0 == 0.0), "one pane: no header, so no ×");
}

#[test]
fn with_one_pane_there_is_no_cross_and_ctrl_shift_w_closes_the_tab() {
    use slint::private_unstable_api::re_exports::KeyEvent;
    let f = open();
    f.app.run(Command::NewTab);
    f.until("two tabs", |f| f.tabs() == 2 && f.panes() == 1);
    assert!(headers(&f).iter().all(|h| h.0 == 0.0 && h.1.is_empty()), "no header, so no ×");
    let mut e = KeyEvent::default();
    e.text = "w".into();
    e.modifiers.control = true;
    e.modifiers.shift = true;
    let window = keys::Window { asking: false, finding: false, application: false, rows: 24, has_shell: true, panes: 1, ghost: false };
    assert_eq!(keys::shortcut(&e, &window), Some(Pressed::Command(Stroke::Do(Do::Close))));
    f.do_(Do::Close);
    f.until("one tab", |f| f.tabs() == 1);
}

#[test]
fn a_header_names_a_minds_pane_with_its_name_and_a_persons_as_you() {
    let f = open();
    f.layout(2);
    f.agent("split_pane", json!({ "direction": "right" })).unwrap();
    f.until("three panes", |f| f.panes() == 3);
    f.quiet();
    let h = headers(&f);
    assert_eq!(h[0].3, "you");
    assert!(h[1].3.starts_with("Mind ") && h[1].3.len() == "Mind xxxx".len(), "{:?}", h[1].3);
    assert_eq!(h[1].3, f.app.ui(|ui| ui.get_panes().iter().find(|p| p.edge == 3).map(|p| p.label.to_string()).unwrap()));
}

#[test]
fn a_long_folder_is_shortened_from_the_left_and_keeps_its_end() {
    use crate::view_panes::header_dir;
    use std::path::Path;
    let short = "/home/person/projects/terminal";
    assert_eq!(header_dir(Path::new(short)), short);
    let exactly = format!("/{}", "a".repeat(39));
    assert_eq!(exactly.chars().count(), 40);
    assert_eq!(header_dir(Path::new(&exactly)), exactly, "40 characters are kept whole");
    let long = "/home/person/projects/a-very-long-project-name/crates/terminal/src/deeply/nested/last";
    assert!(long.chars().count() >= 40);
    let shown = header_dir(Path::new(long));
    assert!(shown.starts_with('\u{2026}'), "{shown}");
    assert_eq!(shown.chars().count(), 40);
    assert!(shown.ends_with("nested/last"), "the end stays: {shown}");
    assert!(long.ends_with(&shown[3..]), "what is kept is the real tail");
    let wide = format!("/{}/\u{e9}\u{e9}\u{e9}", "d".repeat(60));
    assert_eq!(header_dir(Path::new(&wide)).chars().count(), 40, "counted in characters, not bytes");
}

#[test]
fn every_layout_leaves_each_pane_room_for_its_header_and_a_row_of_text() {
    use crate::panes::{cells, Canvas, HEADER, PAD_MANY};
    let canvas = Canvas { w: 1280.0, h: 700.0, cell_w: 8.4, cell_h: 21.0 };
    let f = open();
    f.app.run(Command::Canvas { width: canvas.w, height: canvas.h, cell_width: canvas.cell_w, cell_height: canvas.cell_h });
    for n in 2..=6usize {
        f.layout(n);
        f.quiet();
        let drawn = f.drawn();
        assert_eq!(drawn.len(), n);
        let heads = headers(&f);
        for (i, ((_, _, _, h, _), head)) in drawn.iter().zip(&heads).enumerate() {
            assert_eq!(head.0, HEADER, "{n} panes: pane {i} wears a header");
            let height = canvas.h * h;
            assert!(height >= HEADER + 2.0 * PAD_MANY + 2.0 * canvas.cell_h, "{n} panes: pane {i} is {height}px high, no room under its header");
        }
        let sizes: Vec<_> = f.app.model(|m| m.active_group().map(|g| m.panes_of(g).map(|t| t.session.geometry().1).collect::<Vec<_>>()).unwrap());
        let rects = f.app.model(|m| m.active_group().unwrap().rects());
        for (rect, size) in rects.iter().zip(&sizes) {
            assert_eq!(*size, cells(&canvas, rect, PAD_MANY), "{n} panes: the shell is told the room under the header");
            assert!(f64::from(size.0) * f64::from(canvas.cell_h) + f64::from(HEADER + 2.0 * PAD_MANY) <= f64::from(canvas.h * rect.h) + 1e-3, "{n} panes: the rows fit under the header");
        }
    }
    f.layout(1);
    assert!(headers(&f).iter().all(|h| h.0 == 0.0));
}
