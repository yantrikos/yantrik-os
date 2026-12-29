use super::*;
use crate::show_app::{decide, Caller, Situation};

fn entry(id: &str, name: &str) -> DesktopEntry {
    DesktopEntry { app_id: id.into(), name: name.into(), exec: format!("{id} %f"), ..Default::default() }
}

fn ask(name: &str, installed: &[DesktopEntry]) -> Result<String, String> {
    let s = Situation { caller: Caller::AttachedMind, persons_turn: true, shown_this_turn: 0, locked: false, private: false, installed };
    decide(name, &s).map(|shown| shown.app_id)
}

#[test]
fn the_browser_is_found_under_its_usual_names_where_one_runs() {
    // A machine with Chromium, whose catalogue has no entry the word "browser" matches.
    let apps = with_browser(&[entry("yantrik-notes", "Notes")], true);
    for said in ["browser", "web browser", "Web-Browser", "chromium", "my browser", "the browser", "chrome", "firefox"] {
        assert_eq!(ask(said, &apps).as_deref(), Ok("browser"), "{said}");
    }
}

#[test]
fn a_machine_without_a_browser_still_says_so() {
    let apps = with_browser(&[entry("yantrik-notes", "Notes")], false);
    assert!(ask("browser", &apps).unwrap_err().contains("not installed"));
}

#[test]
fn an_entry_the_catalogue_has_is_not_displaced() {
    let apps = with_browser(&[entry("chromium", "Chromium")], true);
    assert_eq!(ask("chromium", &apps).as_deref(), Ok("chromium"));
    assert_eq!(ask("notes", &apps).unwrap_err().contains("not installed"), true);
}

#[test]
fn no_other_word_becomes_the_browser() {
    let apps = with_browser(&[entry("yantrik-notes", "Notes")], true);
    for said in ["terminal", "brows", "browser; rm", "browsers"] {
        assert!(ask(said, &apps).is_err(), "{said}");
    }
}

#[test]
fn the_words_for_the_browser_are_told_apart_from_other_apps() {
    for said in ["browser", "Web Browser", "web_browser", " chromium ", "my browser"] {
        assert!(names_the_browser(said), "{said}");
    }
    for said in ["notes", "terminal", "browsers", ""] {
        assert!(!names_the_browser(said), "{said}");
    }
}
