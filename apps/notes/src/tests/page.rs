//! A note as a page you read (#1650): the tick, the opening, the names, and Write from where it
//! was read.

use serde_json::json;
use slint::Model as _;
use yantrik_app::app::WindowId;
use yantrik_testing::TestApp;

use super::read_only::{read_only_library, READ_ONLY};
use super::{act, autosave, file, killed_and_started_again, note, notice, settle, started, state, vault, with_note};
use crate::command::{Command, WindowAction};
use crate::pane::Cue;
use crate::update::said;
use crate::Notes;

const TASKS: &str = "- [ ] Send Priya the quote\n- [x] Book the room\n\nA closing line.\n";
/// "# Plan", a blank line, then the tasks: the first task is on line 2 (0-based).
const FIRST_TASK: usize = 2;

fn tick(app: &TestApp<Notes>, line: usize) {
    app.run(Command::Window(WindowAction::Tick(line)));
    settle(app);
}

fn text(app: &TestApp<Notes>) -> String {
    app.model(|m| m.current().unwrap().text().to_string())
}

fn page_done(app: &TestApp<Notes>, window: WindowId) -> Vec<bool> {
    app.window(window, |ui| {
        let blocks = ui.get_page_blocks();
        (0..blocks.row_count()).map(|i| blocks.row_data(i).unwrap()).filter(|b| b.kind == 6).map(|b| b.done).collect()
    })
    .unwrap()
}

fn planned() -> (TestApp<Notes>, std::path::PathBuf) {
    let app = started();
    let answer = note(&app, "Plan", TASKS);
    let path = std::path::PathBuf::from(answer["path"].as_str().unwrap());
    let id = path.file_name().unwrap().to_string_lossy().to_string();
    // Opened from the library, a note is a page.
    app.run(Command::Window(WindowAction::Open { id, trash: false }));
    settle(&app);
    (app, path)
}

#[test]
fn a_tick_changes_that_line_alone_is_saved_and_one_undo_takes_it_back() {
    let (app, path) = planned();
    assert!(app.model(|m| m.pane.preview), "a note opened from the library is a page");
    assert_eq!(page_done(&app, WindowId::PRIMARY), [false, true]);
    tick(&app, FIRST_TASK);
    assert_eq!(text(&app), "# Plan\n\n- [x] Send Priya the quote\n- [x] Book the room\n\nA closing line.\n");
    assert_eq!(page_done(&app, WindowId::PRIMARY), [true, true], "the box is filled");
    assert!(app.model(|m| m.unsaved()), "the tick is an edit");
    autosave(&app);
    assert_eq!(state(&app)["status"], "All changes saved");
    assert!(file(&path).contains("- [x] Send Priya the quote"));
    // Ticked again, it is unticked; and undo walks back through the ticks one at a time.
    tick(&app, FIRST_TASK);
    assert!(text(&app).contains("- [ ] Send Priya the quote"));
    tick(&app, FIRST_TASK);
    app.run(Command::Window(WindowAction::Undo));
    settle(&app);
    assert!(text(&app).contains("- [ ] Send Priya the quote"), "one undo, one step");
    autosave(&app);
    assert!(file(&path).contains("- [ ] Send Priya the quote"));
    assert_eq!(page_done(&app, WindowId::PRIMARY), [false, true]);
}

#[test]
fn a_tick_in_one_window_is_followed_by_the_other() {
    let (app, _) = planned();
    let answer = act(&app, "open_in_new_window", json!({})).unwrap();
    let second = WindowId(answer["window"].as_u64().unwrap() as u32);
    assert!(app.model(move |m| m.pane_of(second).unwrap().preview), "the new window reads the page too");
    app.run(Command::From { window: WindowId::PRIMARY, command: Box::new(Command::Window(WindowAction::Tick(FIRST_TASK))) });
    settle(&app);
    assert_eq!(page_done(&app, second), [true, true], "the other window's page follows");
    assert_eq!(page_done(&app, WindowId::PRIMARY), [true, true]);
    let editor = app.window(second, |ui| ui.get_content().to_string()).unwrap();
    assert!(editor.contains("- [x] Send Priya"), "and its text");
    // And back, from the second window.
    app.run(Command::From { window: second, command: Box::new(Command::Window(WindowAction::Tick(FIRST_TASK))) });
    settle(&app);
    assert_eq!(page_done(&app, WindowId::PRIMARY), [false, true]);
}

#[test]
fn a_tick_is_refused_in_a_read_only_library_and_in_the_trash_and_off_a_line_that_is_no_task() {
    let (app, _) = read_only_library();
    let before = text(&app);
    app.run(Command::Window(WindowAction::Tick(0)));
    settle(&app);
    assert_eq!(notice(&app), READ_ONLY);
    assert_eq!(text(&app), before);
    assert_eq!(act(&app, "tick", json!({ "line": 1 })), Err(READ_ONLY.to_string()));

    let (app, _) = planned();
    // A line that holds no task: nothing changes, and it is said.
    tick(&app, 0);
    assert_eq!(notice(&app), said::NOT_A_TASK);
    assert!(!app.model(|m| m.unsaved()));
    assert_eq!(act(&app, "tick", json!({ "line": 1 })), Err(said::NOT_A_TASK.to_string()));
    // The note changed under the page: its first line is no task any more.
    app.run(Command::Edit("# Plan\n\nno tasks here\n".into()));
    tick(&app, FIRST_TASK);
    assert_eq!(notice(&app), said::NOT_A_TASK);
    assert_eq!(text(&app), "# Plan\n\nno tasks here\n");

    let (app, _) = planned();
    act(&app, "trash", json!({})).unwrap();
    let binned = app.model(|m| m.library.iter().find(|n| n.trash).unwrap().id.clone());
    act(&app, "set_folder", json!({ "folder": "trash" })).unwrap();
    act(&app, "open_note", json!({ "title": format!("trash:{binned}") })).unwrap();
    let before = text(&app);
    tick(&app, FIRST_TASK);
    assert_eq!(notice(&app), said::IN_TRASH);
    assert_eq!(text(&app), before);
    assert_eq!(act(&app, "tick", json!({ "line": 3 })), Err(said::IN_TRASH.to_string()));
}

#[test]
fn a_mind_ticks_by_line_graded_like_set_content_and_describe_counts_the_tasks() {
    let (app, path) = planned();
    assert_eq!(state(&app)["tasks"], json!({ "done": 1, "open": 1 }));
    let answer = act(&app, "tick", json!({ "line": 3 })).expect("line 3 is the first task, counting from 1");
    assert_eq!(answer["saved"], true);
    assert_eq!(answer["matches_disk"], true);
    assert!(file(&path).contains("- [x] Send Priya"));
    assert_eq!(state(&app)["tasks"], json!({ "done": 2, "open": 0 }));
    assert!(act(&app, "tick", json!({ "line": 0 })).is_err(), "there is no line 0");
    let spec = {
        let mut table = yantrik_app::intents::Intents::<Notes>::new();
        <Notes as yantrik_app::app::App>::intents(&mut table);
        table.specs().into_iter().find(|s| s.name == "tick").unwrap()
    };
    assert_eq!(spec.permission, "sensitive");
}

#[test]
fn notes_opens_on_the_note_it_was_last_in_and_on_the_newest_when_that_is_gone() {
    let app = started();
    note(&app, "Older", "one\n");
    let newest = note(&app, "Newest", "three\n")["filename"].as_str().unwrap().to_string();
    let middle = note(&app, "Middle", "two\n")["filename"].as_str().unwrap().to_string();
    // Three distinct times, the one called Newest the latest, whatever order they were made in.
    let at = |secs: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + secs);
    for (file, secs) in [(&newest, 300), (&middle, 200)] {
        let f = std::fs::OpenOptions::new().write(true).open(vault(&app).join(file)).unwrap();
        f.set_modified(at(secs)).unwrap();
    }
    let older = app.model(|m| m.library.iter().find(|n| n.title() == "Older").unwrap().id.clone());
    let f = std::fs::OpenOptions::new().write(true).open(vault(&app).join(&older)).unwrap();
    f.set_modified(at(100)).unwrap();
    app.run(Command::Window(WindowAction::Open { id: older.clone(), trash: false }));
    settle(&app);
    app.run_writes();
    let again = killed_and_started_again(app);
    let open = again.model(|m| m.current().map(|c| c.id().to_string()));
    assert_eq!(open, Some(older.clone()), "the last note is there");
    assert!(again.model(|m| m.pane.preview), "as a page");
    assert!(again.ui(|ui| ui.get_page_blocks().row_count()) > 0);
    // That note gone: the newest.
    std::fs::remove_file(vault(&again).join(&older)).unwrap();
    let _ = std::fs::remove_file(vault(&again).join(&older).with_extension("meta"));
    let paths = again.paths();
    drop(again);
    let third = TestApp::<Notes>::start_at(paths, Vec::new());
    settle(&third);
    let open = third.model(|m| m.current().map(|c| c.id().to_string()));
    assert_eq!(open, Some(newest), "the newest of the notes left, by their times");
    assert_ne!(open, Some(middle));
}

#[test]
fn an_agent_opening_a_note_does_not_move_the_note_notes_reopens_on() {
    let app = started();
    let alpha = note(&app, "Alpha", "one\n")["filename"].as_str().unwrap().to_string();
    note(&app, "Beta", "two\n");
    app.run(Command::Window(WindowAction::Open { id: alpha.clone(), trash: false }));
    settle(&app);
    assert_eq!(app.model(|m| m.kept.last_in(WindowId::PRIMARY).map(String::from)), Some(alpha.clone()));
    let pending = app.act_as(yantrik_testing::Call::new("open_note", json!({ "title": "Beta" })).as_agent("mind")).unwrap();
    pending.settle().unwrap();
    settle(&app);
    assert_eq!(app.model(|m| m.current().unwrap().title()), "Beta", "the agent's call did open it");
    assert_eq!(app.model(|m| m.kept.last_in(WindowId::PRIMARY).map(String::from)), Some(alpha), "but it is not the note kept");
}

#[test]
fn a_tick_on_a_lone_cr_line_end_never_flips_another_box() {
    let app = started();
    let answer = note(&app, "Cr", "- [ ] a\r- [ ] b\r");
    let id = answer["filename"].as_str().unwrap().to_string();
    app.run(Command::Window(WindowAction::Open { id, trash: false }));
    settle(&app);
    // The line after "# Cr" and a blank one: a is line 2, b is line 3.
    tick(&app, 3);
    assert_eq!(text(&app), "# Cr\n\n- [ ] a\r- [x] b\r\n", "b's own box");
    tick(&app, 0);
    assert_eq!(text(&app), "# Cr\n\n- [ ] a\r- [x] b\r\n", "a heading line is no task");
}

#[test]
fn an_empty_library_opens_on_the_empty_page_and_a_new_note_opens_for_writing() {
    let app = started();
    assert_eq!(state(&app)["open_note"], json!(null));
    app.run(Command::Window(WindowAction::New(None)));
    settle(&app);
    assert!(!app.model(|m| m.pane.preview), "a new note opens in Write");
}

#[test]
fn the_notes_a_note_names_and_the_notes_that_name_it_are_links_and_a_press_opens_one() {
    let app = started();
    let quote = note(&app, "Pump quote", "Three quotes.\n")["filename"].as_str().unwrap().to_string();
    note(&app, "Calendar", "Busy.\n");
    note(&app, "Binned", "In the bin.\n");
    act(&app, "trash", json!({})).unwrap();
    let brief = note(&app, "Brief", "Uses [[pump quote]] and the note \"Calendar\", not \"Binned\".\n")["filename"]
        .as_str()
        .unwrap()
        .to_string();
    note(&app, "Mentions", "It cites \"Brief\" by name.\n");
    app.run(Command::Window(WindowAction::Open { id: brief.clone(), trash: false }));
    settle(&app);
    let (names, named_by) = app.ui(|ui| {
        let t = |m: slint::ModelRc<crate::PageLink>| (0..m.row_count()).map(|i| m.row_data(i).unwrap().title.to_string()).collect::<Vec<_>>();
        (t(ui.get_page_names()), t(ui.get_page_named_by()))
    });
    assert_eq!(names, ["Pump quote", "Calendar"], "a trashed note is named by no one");
    assert_eq!(named_by, ["Mentions"]);
    // Pressed: that note opens, in this window.
    app.ui(move |ui| ui.invoke_open_named(quote.clone().into()));
    settle(&app);
    assert_eq!(app.model(|m| m.current().unwrap().title()), "Pump quote");
    let named_by = app.ui(|ui| {
        let m = ui.get_page_named_by();
        (0..m.row_count()).map(|i| m.row_data(i).unwrap().title.to_string()).collect::<Vec<_>>()
    });
    assert_eq!(named_by, ["Brief"]);
}

#[test]
fn write_lands_where_the_page_was_read_and_read_comes_back() {
    let (app, _) = planned();
    app.run(Command::Window(WindowAction::WriteAt(3)));
    assert!(!app.model(|m| m.pane.preview));
    let offset = "# Plan\n\n- [ ] Send Priya the quote\n".len() as i32;
    // A later update (a timer, a job's end) clears a cue once its render is done, so the cue is
    // looked for where the command set it: the command is repeated until the model holds it
    // (it only moves to Write and sets the cues, so repeating changes nothing).
    let mut cues = Vec::new();
    for _ in 0..50 {
        app.run(Command::Window(WindowAction::WriteAt(3)));
        cues = app.model(|m| m.pane.cues.clone());
        if cues.contains(&Cue::CaretAt(offset)) {
            break;
        }
    }
    assert!(cues.contains(&Cue::CaretAt(offset)), "{cues:?}");
    assert_eq!(crate::view::page::offset_of_line("# Plan\n\n- [ ] Send Priya the quote\n", 3) as i32, offset);
    assert!(!app.model(|m| m.unsaved()), "going to Write changes nothing");
    app.run(Command::Window(WindowAction::Preview));
    assert!(app.model(|m| m.pane.preview));
}

#[test]
fn a_page_is_built_from_a_long_note_in_a_moment() {
    let body: String = (0..2000).map(|i| if i % 5 == 0 { format!("## Part {i}\n") } else { format!("- [ ] item {i} with **words** and [[Note {i}]]\n") }).collect();
    let started_at = std::time::Instant::now();
    let blocks = crate::view::page::blocks(&body, "x");
    let names = crate::names::cites(&body);
    let took = started_at.elapsed();
    eprintln!("a 2,000-line note: {} blocks, {} names, {took:?} (debug build)", blocks.len(), names.len());
    assert_eq!(blocks.len(), 2000);
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");
    let (app, _) = with_note("Long");
    app.run(Command::Edit(format!("# Long\n\n{body}")));
    settle(&app);
    app.run(Command::Window(WindowAction::Preview));
    assert_eq!(app.model(|m| m.pane.page.blocks.len()), 2000);
}
