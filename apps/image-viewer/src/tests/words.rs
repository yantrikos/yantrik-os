//! The words in pictures, headless: a stand-in for the text reader (a script that answers the
//! reader's protocol), real pictures in a folder, and the wall asked by a word.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use slint::{ComponentHandle as _, Model as _};
use yantrik_app::app::WindowId;
use yantrik_app::mind::fake::FakeMind;
use yantrik_app::{Paths, Services};
use yantrik_testing::TestApp;

use super::fixture::{start_with, Folder};
use crate::{ImageViewer, PhotoLibrary};

/// The stand-in reader: says what a real one would of `a.png` and `b.png`, nothing of the rest,
/// and writes down its own process and every request it is sent.
fn stand_in(data: &Path) -> PathBuf {
    let script = r#"#!/bin/sh
echo $$ > "DATA/reader.pid"
while read line; do
  id=${line#*\"id\":}; id=${id%%[,\}]*}
  echo "$line" >> "DATA/reads.log"
  case "$line" in
    *a.png*) lines='[{"text":"Pump 3 diesel","box":[0,0,1,1]},{"text":"Total 41.20","box":[0,2,1,1]}]';;
    *b.png*) lines='[{"text":"Hello there","box":[0,0,1,1]}]';;
    *) lines='[]';;
  esac
  echo "{\"id\": $id, \"lines\": $lines}"
done
"#
    .replace("DATA", &data.display().to_string());
    let file = data.join("stand-in-reader.sh");
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(data.join("test-reader"), file.display().to_string()).unwrap();
    file
}

struct Over {
    app: TestApp<ImageViewer>,
    data: PathBuf,
    #[allow(dead_code)]
    folder: Folder,
}

fn working(app: &TestApp<ImageViewer>) -> String {
    app.ui(|ui| ui.global::<PhotoLibrary>().get_working().to_string())
}

fn reads(data: &Path) -> usize {
    std::fs::read_to_string(data.join("reads.log")).map(|t| t.lines().count()).unwrap_or(0)
}

/// Run the jobs and the timers until nothing is waiting, saying what the foot of the wall said on
/// the way.
fn settle(app: &TestApp<ImageViewer>) -> Vec<String> {
    let mut said = Vec::new();
    for _ in 0..60 {
        while app.run_one_job() {
            said.push(working(app));
        }
        app.advance(Duration::from_millis(300));
        if app.jobs_waiting() == 0 && !app.model(|m| m.library.reading) {
            break;
        }
    }
    said
}

fn over(name: &str) -> Over {
    started(name, false)
}

/// The app over a folder; with `dead` its reader is a program that exits at once.
fn started(name: &str, dead: bool) -> Over {
    let folder = Folder::new(name);
    let paths = Paths::temporary("image-viewer");
    let data = paths.data_dir().to_path_buf();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("test-pictures"), folder.0.display().to_string()).unwrap();
    stand_in(&data);
    if dead {
        let program = data.join("dead-reader.sh");
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(data.join("test-reader"), program.display().to_string()).unwrap();
    }
    let app = TestApp::<ImageViewer>::start_at_with(paths, Vec::new(), std::sync::Arc::new(FakeMind::new()), Services::fakes());
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_layout(800.0, 1));
    Over { app, data, folder }
}

fn why_of_first_tile(app: &TestApp<ImageViewer>) -> String {
    app.ui(|ui| ui.global::<PhotoLibrary>().get_rows().row_data(0).unwrap().tiles.row_data(0).unwrap().why.to_string())
}

#[test]
fn the_words_are_read_while_the_foot_says_so_and_then_it_says_nothing() {
    let o = over("words-read");
    let said = settle(&o.app);
    assert!(said.iter().any(|s| s == "Reading the words in 3 more pictures"), "{said:?}");
    assert!(said.iter().any(|s| s == "Looking at your folders"), "{said:?}");
    assert_eq!(working(&o.app), "", "nothing is said once every picture is read");
    assert_eq!(o.app.jobs_waiting(), 0, "and nothing is left running");
    // a.png and b.png went to the reader; notes.png (text named like a picture) did not.
    assert_eq!(reads(&o.data), 2);
    assert_eq!(o.app.model(|m| m.library.unread), 0);
}

#[test]
fn a_picture_is_asked_for_by_a_word_that_was_in_it_and_says_why() {
    let o = over("words-ask");
    settle(&o.app);
    let app = &o.app;
    let r = app.act("search", json!({ "text": "Pump" })).unwrap().settle().unwrap();
    settle(app);
    app.advance(Duration::ZERO);
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_answer().to_string()), "1 picture: the word \u{201c}Pump\u{201d} is in it", "{r}");
    assert_eq!(why_of_first_tile(app), "the word \u{201c}Pump\u{201d}");

    // A prefix; and every word must be in the picture (or its name).
    app.act("search", json!({ "text": "hel" })).unwrap().settle().unwrap();
    settle(app);
    assert_eq!(app.model(|m| m.library.question.as_ref().unwrap().hits.len()), 1);
    app.act("search", json!({ "text": "pump hello" })).unwrap().settle().unwrap();
    settle(app);
    assert_eq!(app.model(|m| m.library.question.as_ref().unwrap().hits.len()), 0, "no one picture has both");
    app.act("search", json!({ "text": "pump total diesel" })).unwrap().settle().unwrap();
    settle(app);
    assert_eq!(app.model(|m| m.library.question.as_ref().unwrap().hits.len()), 1);
    // What P1 finds by name is still found by name, with its own sentence.
    app.act("search", json!({ "text": "a.png" })).unwrap().settle().unwrap();
    settle(app);
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_answer().to_string()), "1 picture matches \u{201c}a.png\u{201d}");
    assert_eq!(why_of_first_tile(app), "its name");
}

#[test]
fn the_back_of_a_picture_shows_its_words_or_none_or_not_read_yet() {
    let o = over("words-back");
    let app = &o.app;
    let back = |app: &TestApp<ImageViewer>| app.ui(|ui| {
        let b = ui.global::<PhotoLibrary>().get_back();
        (b.words.to_string(), b.read)
    });
    // Before anything is read: a picture chosen says it is not read yet.
    while app.run_one_job() {
        if app.model(|m| m.library.reading) {
            break;
        }
    }
    app.act("select", json!({ "path": o.folder.text("a.png") })).unwrap().settle().unwrap();
    assert_eq!(back(app), (String::new(), false));
    // The reading goes on; the chosen picture's back fills in as it is read.
    settle(app);
    assert_eq!(back(app), ("Pump 3 diesel\nTotal 41.20".to_string(), true));
    // Chosen again later, from the index.
    app.act("select", json!({ "path": o.folder.text("b.png") })).unwrap().settle().unwrap();
    app.run_jobs();
    assert_eq!(back(app), ("Hello there".to_string(), true));
    app.act("select", json!({ "path": o.folder.text("notes.png") })).unwrap().settle().unwrap();
    app.run_jobs();
    assert_eq!(back(app), (String::new(), true), "read, and nothing in it: None.");
}

#[test]
fn a_picture_read_once_is_not_read_again_when_the_library_is_listed_again() {
    let o = over("words-once");
    settle(&o.app);
    assert_eq!(reads(&o.data), 2);
    o.app.act("library", json!({})).unwrap().settle().unwrap();
    settle(&o.app);
    assert_eq!(reads(&o.data), 2, "nothing changed: nothing is read");
    assert_eq!(working(&o.app), "");
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

#[test]
fn closing_the_window_stops_the_reader_and_the_reading() {
    let o = over("words-close");
    settle(&o.app);
    let pid = std::fs::read_to_string(o.data.join("reader.pid")).unwrap().trim().to_string();
    assert!(alive(&pid), "the reader is kept running while the window is open");
    o.app.close_requested(WindowId::PRIMARY);
    let mut gone = false;
    for _ in 0..100 {
        if !alive(&pid) {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(gone, "the reader's process is ended with the window");
    assert!(o.app.model(|m| m.library.reader.is_none()));
}

#[test]
fn closing_before_the_first_picture_is_read_reads_nothing() {
    let o = over("words-close-early");
    // Up to the moment the first read is queued.
    while o.app.run_one_job() {
        if o.app.model(|m| m.library.reading) {
            break;
        }
    }
    assert!(o.app.model(|m| m.library.reading));
    o.app.close_requested(WindowId::PRIMARY);
    settle(&o.app);
    assert_eq!(reads(&o.data), 0, "a reading that was about to start does not");
    assert!(!o.data.join("reader.pid").exists(), "and no reader was started");
    // The window is gone, so the model is what says it.
    assert_eq!(o.app.model(|m| m.library.working_text()), "");
}

#[test]
fn on_a_battery_under_twenty_percent_nothing_is_read() {
    use crate::library::work::{on_low_battery, read_words, End};
    let power = std::env::temp_dir().join(format!("yantrik-power-{}", std::process::id()));
    let supply = |name: &str, kind: &str, status: &str, capacity: &str| {
        let dir = power.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("type"), kind).unwrap();
        std::fs::write(dir.join("status"), status).unwrap();
        std::fs::write(dir.join("capacity"), capacity).unwrap();
    };
    let _ = std::fs::remove_dir_all(&power);
    assert!(!on_low_battery(&power), "no power supplies at all: a desktop");
    supply("AC", "Mains", "", "");
    supply("BAT0", "Battery", "Discharging\n", "19\n");
    assert!(on_low_battery(&power), "on battery at 19%");
    supply("BAT0", "Battery", "Discharging\n", "20\n");
    assert!(!on_low_battery(&power), "20% is enough");
    supply("BAT0", "Battery", "Charging\n", "5\n");
    assert!(!on_low_battery(&power), "on the charger it does not matter");
    // Two batteries: the machine's charge is the sum of energy_now over the sum of energy_full.
    let energy = |name: &str, status: &str, now: &str, full: &str| {
        supply(name, "Battery", status, "50\n");
        std::fs::write(power.join(name).join("energy_now"), now).unwrap();
        std::fs::write(power.join(name).join("energy_full"), full).unwrap();
    };
    energy("BAT0", "Discharging\n", "1000\n", "10000\n");
    energy("BAT1", "Discharging\n", "10000\n", "10000\n");
    assert!(!on_low_battery(&power), "one low battery beside a full one: 55% between them");
    energy("BAT1", "Discharging\n", "100\n", "10000\n");
    assert!(on_low_battery(&power), "5.5% between them");
    // Without energy figures the mean of the capacities is used.
    let _ = std::fs::remove_dir_all(&power);
    supply("BAT0", "Battery", "Discharging\n", "5\n");
    supply("BAT1", "Battery", "Discharging\n", "95\n");
    assert!(!on_low_battery(&power), "mean 50%");
    supply("BAT1", "Battery", "Discharging\n", "10\n");
    assert!(on_low_battery(&power), "mean 7.5%");

    // And the reading itself: under 20% on battery it reads none and says why.
    let o = over("words-battery");
    let places = o.app.model(|m| m.library.places.clone()).unwrap();
    supply("BAT0", "Battery", "Discharging\n", "10\n");
    let client = yantrik_ocr_client::Client::of_program(places.reader.clone().unwrap(), &[]);
    let step = read_words(&places, &client, &yantrik_photos::texts::Tries::default(), &yantrik_app::jobs::Cancel::new(), &power);
    assert_eq!((step.end, step.read.len()), (End::LowBattery, 0));
    assert_eq!(reads(&o.data), 0);
    let _ = std::fs::remove_dir_all(&power);
}

#[test]
fn what_was_read_in_a_picture_is_not_in_what_a_mind_is_told() {
    let o = over("words-privacy");
    settle(&o.app);
    let app = &o.app;
    app.act("search", json!({ "text": "pump" })).unwrap().settle().unwrap();
    settle(app);
    app.act("select", json!({ "path": o.folder.text("a.png") })).unwrap().settle().unwrap();
    app.run_jobs();
    let own = app.describe().to_string();
    assert!(!own.contains("diesel") && !own.contains("41.20"), "even the person's own describe holds no words read: {own}");
    let agent = app.describe_as_agent("tok-words-test").to_string();
    assert!(!agent.contains("diesel") && !agent.contains("41.20") && !agent.contains("Pump"), "{agent}");
    // The folder is outside the home, so no mind may be shown these pictures: a word read in one
    // finds nothing for a mind, and counts nothing.
    let r = app
        .act_as(yantrik_testing::Call::new("search", json!({ "text": "diesel" })).as_agent("tok-words-test"))
        .unwrap()
        .settle()
        .unwrap();
    settle(app);
    assert_eq!(r["pictures"], json!(0), "{r}");
    assert_eq!(r["answer"], json!("No picture matches \u{201c}diesel\u{201d}"), "{r}");
}

#[test]
fn the_viewer_started_on_a_file_does_not_read_the_library() {
    let folder = Folder::new("words-viewer");
    let (app, _) = start_with(FakeMind::new(), vec![folder.path("a.png").into()]);
    app.run_jobs();
    assert!(!app.model(|m| m.library.reading));
    assert_eq!(app.jobs_waiting(), 0);
}

#[test]
fn a_picture_the_reader_cannot_read_does_not_stop_the_others() {
    let o = over("words-unreadable");
    // The reader answers an error for b.png, as it would for a truncated download.
    let script = std::fs::read_to_string(o.data.join("stand-in-reader.sh")).unwrap();
    let script = script.replace(r#"*b.png*) lines='[{"text":"Hello there","box":[0,0,1,1]}]';;"#, r#"*b.png*) echo "{\"id\": $id, \"error\": \"cannot read it\"}"; continue;;"#);
    std::fs::write(o.data.join("stand-in-reader.sh"), script).unwrap();
    settle(&o.app);
    assert_eq!(o.app.model(|m| m.library.unread), 0, "every picture is read, the unreadable one as having none");
    assert!(!o.app.model(|m| m.library.reading));
    assert_eq!(o.app.model(|m| m.library.read_failures), 0);
    let a_png = o.folder.path("a.png");
    let id = o.app.model(move |m| m.library.by_path(&a_png).map(|p| p.id)).unwrap();
    assert_eq!(yantrik_photos::Index::open_or_rebuild(&o.data.join("library.db")).unwrap().words_of(id).unwrap().as_deref(), Some("Pump 3 diesel\nTotal 41.20"));
    o.app.act("select", json!({ "path": o.folder.text("b.png") })).unwrap().settle().unwrap();
    o.app.run_jobs();
    let (words, read) = o.app.ui(|ui| {
        let b = ui.global::<PhotoLibrary>().get_back();
        (b.words.to_string(), b.read)
    });
    assert_eq!((words.as_str(), read), ("", true));
}

#[test]
fn a_fresh_listing_keeps_the_reader_it_has() {
    let o = over("words-one-reader");
    settle(&o.app);
    let first = o.app.model(|m| m.library.reader.clone()).expect("a reader");
    o.app.act("library", json!({})).unwrap().settle().unwrap();
    settle(&o.app);
    let second = o.app.model(|m| m.library.reader.clone()).expect("a reader");
    assert!(std::sync::Arc::ptr_eq(&first, &second), "never a second reader for one window");
}

#[test]
fn a_question_of_ten_thousand_characters_is_a_few_words_and_one_lookup() {
    let o = over("words-long");
    settle(&o.app);
    let long = (0..5_000).map(|i| format!("w{}", i % 700)).collect::<Vec<_>>().join(" ");
    assert!(long.len() > 10_000 - 2_000);
    o.app.act("search", json!({ "text": long })).unwrap().settle().unwrap();
    assert!(o.app.model(|m| m.library.looking.is_some()), "one lookup is running");
    settle(&o.app);
    assert_eq!(o.app.model(|m| m.library.question.as_ref().unwrap().asked.words.len()), 8);
    assert_eq!(o.app.jobs_waiting(), 0);
    assert!(o.app.model(|m| m.library.looking.is_none()), "and it is over");
}

/// Run the jobs, moving the clock past the retry pause each time, until nothing is waiting.
fn settle_slowly(app: &TestApp<ImageViewer>) {
    for _ in 0..40 {
        while app.run_one_job() {}
        app.advance(Duration::from_secs(61));
        if app.jobs_waiting() == 0 && !app.model(|m| m.library.reading) {
            break;
        }
    }
}

fn stored(data: &Path) -> usize {
    let ix = yantrik_photos::Index::open_or_rebuild(&data.join("library.db")).unwrap();
    ix.pictures().unwrap().iter().filter(|p| ix.words_of(p.id).unwrap().is_some()).count()
}

#[test]
fn a_reader_that_exits_at_once_marks_no_picture_as_read_and_reading_stops_with_a_failure() {
    let o = started("words-dead-reader", true);
    settle_slowly(&o.app);
    // notes.png is text named like a picture: that one is the picture's own doing, and no reader
    // is asked about it. Every picture the reader was asked about is still waiting.
    assert_eq!(stored(&o.data), 1, "only notes.png is stored as read: the reader is what failed for the others");
    assert_eq!(o.app.model(|m| m.library.read_failures), 3, "it stopped after MOST_FAILURES, with the failure, not Done");
    assert!(!o.app.model(|m| m.library.reading));
    assert_eq!(working(&o.app), "");
    assert!(o.app.model(|m| m.library.unread) > 0, "and they are still waiting to be read");
}

#[test]
fn a_reader_that_exits_only_for_one_file_name_leaves_that_picture_unreadable_and_reads_the_rest() {
    let o = over("words-one-bad");
    let script = std::fs::read_to_string(o.data.join("stand-in-reader.sh")).unwrap();
    let script = script.replace(r#"*b.png*) lines='[{"text":"Hello there","box":[0,0,1,1]}]';;"#, "*b.png*) exit 0;;");
    std::fs::write(o.data.join("stand-in-reader.sh"), script).unwrap();
    settle_slowly(&o.app);
    assert_eq!(o.app.model(|m| m.library.unread), 0);
    assert!(!o.app.model(|m| m.library.reading));
    assert_eq!(o.app.model(|m| m.library.read_failures), 0, "the reader was fine: it was the picture");
    let ix = yantrik_photos::Index::open_or_rebuild(&o.data.join("library.db")).unwrap();
    let words = |name: &str| ix.by_path(&o.folder.path(name)).unwrap().and_then(|p| ix.words_of(p.id).unwrap());
    assert_eq!(words("b.png").as_deref(), Some(""), "kept as unreadable after two tries");
    assert_eq!(words("a.png").as_deref(), Some("Pump 3 diesel\nTotal 41.20"), "the others are read with their words");
}
