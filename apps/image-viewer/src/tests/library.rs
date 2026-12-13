//! Library mode, headless: a folder of real pictures as the library's own, the wall as the
//! window draws it, and the three actions.

use serde_json::json;
use slint::{ComponentHandle as _, Model as _};
use yantrik_app::mind::fake::FakeMind;
use yantrik_app::{Paths, Services};
use yantrik_testing::TestApp;

use super::fixture::{start_with, Folder};
use crate::{ImageViewer, PhotoLibrary};

/// The app started with no file, over `folder` as the pictures it reads.
fn library_over(folder: &Folder) -> TestApp<ImageViewer> {
    let paths = Paths::temporary("image-viewer");
    std::fs::create_dir_all(paths.data_dir()).unwrap();
    std::fs::write(paths.data_dir().join("test-pictures"), folder.0.display().to_string()).unwrap();
    let app = TestApp::<ImageViewer>::start_at_with(paths, Vec::new(), std::sync::Arc::new(FakeMind::new()), Services::fakes());
    // The index is read first, and the folders are listed when that has landed.
    app.run_jobs();
    app.run_jobs();
    app
}

fn tiles(app: &TestApp<ImageViewer>) -> usize {
    app.ui(|ui| ui.global::<PhotoLibrary>().get_rows().iter().map(|r| r.tiles.row_count()).sum())
}

#[test]
fn started_with_no_file_it_is_the_wall_of_the_folder() {
    let folder = Folder::new("wall");
    let app = library_over(&folder);
    assert!(app.ui(|ui| ui.get_library()), "no file: the wall");
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_ready()));
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_count()), 3, "a.png, b.png and notes.png (named like a picture)");
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_status().to_string()), "3 pictures");
    // The window is laid out for its width by the wall itself, and every picture is on a row.
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_layout(800.0, 1));
    app.advance(std::time::Duration::ZERO);
    assert_eq!(tiles(&app), 3);
    let d = app.describe();
    assert_eq!(d["state"]["mode"], json!("library"));
    assert_eq!(d["state"]["library_pictures"], json!(3));
    assert!(d["summary"].as_str().unwrap().starts_with("Photos"));
}

#[test]
fn started_with_a_file_it_is_the_viewer_as_before() {
    let folder = Folder::new("viewer");
    let (app, _) = start_with(FakeMind::new(), vec![folder.path("a.png").into()]);
    app.run_jobs();
    assert!(!app.ui(|ui| ui.get_library()));
    assert_eq!(app.describe()["state"]["mode"], json!("viewer"));
    assert_eq!(app.describe()["state"]["file"], json!("a.png"));
}

#[test]
fn search_select_open_and_the_way_back() {
    let folder = Folder::new("ask");
    let app = library_over(&folder);
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_layout(800.0, 1));
    app.advance(std::time::Duration::ZERO);

    let r = app.act("search", json!({ "text": "a.png" })).unwrap().settle().unwrap();
    assert_eq!(r["answer"], json!("1 picture matches \u{201c}a.png\u{201d}"));
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_answer().to_string()), "1 picture matches \u{201c}a.png\u{201d}");
    assert_eq!(tiles(&app), 1);
    let why = app.ui(|ui| ui.global::<PhotoLibrary>().get_rows().row_data(0).unwrap().tiles.row_data(0).unwrap().why.to_string());
    assert_eq!(why, "its name");

    let r = app.act("select", json!({ "path": folder.text("a.png") })).unwrap().settle().unwrap();
    assert_eq!(r["chosen"], json!("a.png"));
    app.run_jobs();
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_has_back()));
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_back().name.to_string()), "a.png");
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_back().picture.size().width) > 0, "the preview has come");
    assert_eq!(app.describe()["state"]["library_chosen"], json!("a.png"));
    let e = app.act("select", json!({ "path": folder.text("readme.txt") })).unwrap_err();
    assert!(e.contains("not in the library"), "{e}");

    // Choosing is not inspecting: a picture chosen by the `select` action has its details closed.
    assert!(!app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()));

    // The wall's own clear brings every picture back.
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_clear_ask());
    assert_eq!(tiles(&app), 3);
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_answer().to_string()), "");

    // A press on a tile chooses it and opens its details.
    let id = app.ui(|ui| ui.global::<PhotoLibrary>().get_back().id.to_string());
    let press = id.clone();
    app.ui(move |ui| ui.global::<PhotoLibrary>().invoke_select(press.into()));
    app.run_jobs();
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()));
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_selected().to_string()), id);

    // A tile opened is the picture in the viewer, with its folder.
    let open = id.clone();
    app.ui(move |ui| ui.global::<PhotoLibrary>().invoke_open(open.into()));
    app.run_jobs();
    assert!(!app.ui(|ui| ui.get_library()));
    assert_eq!(app.describe()["state"]["file"], json!("a.png"));
    // And "Library" goes back, to the same choice with its details as they were.
    app.ui(|ui| ui.invoke_viewer_library());
    app.run_jobs();
    assert!(app.ui(|ui| ui.get_library()));
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()), "the details were open when the viewer was");
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_selected().to_string()), id);

    // Close details: the details go, the choice stays.
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_close_inspector());
    assert!(!app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()));
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_selected().to_string()), id);
    // An answer that leaves the choice out closes the details too, and clearing it does not
    // open them again.
    let press = id.clone();
    app.ui(move |ui| ui.global::<PhotoLibrary>().invoke_select(press.into()));
    app.run_jobs();
    assert!(app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()));
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_ask("b.png".into()));
    assert!(!app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()), "a.png is not in the answer");
    assert_eq!(app.ui(|ui| ui.global::<PhotoLibrary>().get_selected().to_string()), id, "and is still the chosen one");
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_clear_ask());
    assert!(!app.ui(|ui| ui.global::<PhotoLibrary>().get_inspector_open()));
    let r = app.act("library", json!({})).unwrap().settle().unwrap();
    assert_eq!(r["mode"], json!("library"));
}

#[test]
fn thumbnails_are_asked_for_only_rows_the_list_reads_and_come_from_a_worker() {
    let folder = Folder::new("thumbs");
    let app = library_over(&folder);
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_layout(800.0, 1));
    app.advance(std::time::Duration::ZERO);
    // Reading the rows (as the list does) asks for their thumbnails and returns at once, with the ground.
    let first = app.ui(|ui| {
        let row = ui.global::<PhotoLibrary>().get_rows().row_data(0).unwrap();
        row.tiles.row_data(0).unwrap().thumb.size().width
    });
    assert_eq!(first, 0, "never decoded on the UI thread: the ground until the worker's picture arrives");
    let asked = app.ui(|ui| crate::library::wall::with(ui, |w| w.asked_count()).unwrap());
    assert!(asked >= 1);
    // The worker answers through the event loop; the notes.png that is not a picture stays ground.
    for _ in 0..150 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.tick();
        let got = app.ui(|ui| {
            let rows = ui.global::<PhotoLibrary>().get_rows();
            rows.iter().flat_map(|r| r.tiles.iter().collect::<Vec<_>>()).filter(|t| t.thumb.size().width > 0).count()
        });
        if got == 2 {
            return;
        }
    }
    panic!("the thumbnails never arrived");
}

const AGENT: &str = "tok-library-test";

#[test]
fn a_mind_is_told_only_of_pictures_it_may_be_shown_and_never_of_the_persons_words() {
    use yantrik_testing::Call;
    let folder = Folder::new("mind");
    let app = library_over(&folder);
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_layout(800.0, 1));
    app.advance(std::time::Duration::ZERO);

    // The test folder is outside the home, so an agent may be shown none of it: `search` finds and
    // counts nothing, however it is asked, and says only the count of what it can see.
    let r = app.act_as(Call::new("search", json!({ "text": "a.png" })).as_agent(AGENT)).unwrap().settle().unwrap();
    assert_eq!(r["answer"], json!("No picture matches \u{201c}a.png\u{201d}"), "{r}");
    assert_eq!(r["pictures"], json!(0), "{r}");

    // `select` says one thing for a picture that is there and one that is not.
    let there = app.act_as(Call::new("select", json!({ "path": folder.text("a.png") })).as_agent(AGENT)).unwrap_err();
    let absent = app.act_as(Call::new("select", json!({ "path": folder.text("nothing-like-this.png") })).as_agent(AGENT)).unwrap_err();
    assert_eq!(there, absent);
    assert_eq!(app.model(|m| m.library.selected), None);

    // The person's own window is unchanged: their search finds it, and they can choose it.
    app.act("search", json!({ "text": "a.png" })).unwrap().settle().unwrap();
    assert_eq!(tiles(&app), 1);
    app.act("select", json!({ "path": folder.text("a.png") })).unwrap().settle().unwrap();

    // What the person typed is not read back to a mind, nor how many it matched.
    app.ui(|ui| ui.global::<PhotoLibrary>().invoke_ask("secret-plans".into()));
    let d = app.describe_as_agent(AGENT);
    assert_eq!(d["state"]["library_answer"], json!(""), "{d}");
    assert!(!d.to_string().contains("secret-plans"), "{d}");
    let own = app.describe();
    assert!(own["state"]["library_answer"].as_str().unwrap().contains("secret-plans"), "the person's own view keeps it");
}
