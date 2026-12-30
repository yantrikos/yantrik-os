use super::*;
use crate::show_app::{Caller, MAX_PER_TURN};

fn entry(id: &str, name: &str, exec: &str) -> DesktopEntry {
    DesktopEntry { app_id: id.into(), name: name.into(), exec: exec.into(), ..Default::default() }
}

fn apps() -> Vec<DesktopEntry> {
    vec![
        entry("yantrik-document-editor", "Documents", "yantrik-document-editor %f"),
        entry("evince", "Document Viewer", "evince %f"),
        entry("yantrik-libreoffice", "LibreOffice", "soffice %f"),
    ]
}

const PLAIN: FileFacts = FileFacts { regular: true, executable: false, linked: false };

fn turn(installed: &[DesktopEntry]) -> Situation<'_> {
    Situation { caller: Caller::AttachedMind, persons_turn: true, shown_this_turn: 0, locked: false, private: false, installed }
}

fn open(file: &str, facts: FileFacts, handler: Handler, installed: &[DesktopEntry]) -> Result<Opened, String> {
    decide(file, facts, handler, &turn(installed))
}

#[test]
fn a_made_web_page_opens_in_the_browser_and_the_answer_settles_it() {
    let a = apps();
    let o = open("new-year-countdown.html", PLAIN, Handler::Browser, &a).unwrap();
    assert_eq!(o.receipt, "Opened new-year-countdown.html for you");
    assert!(o.answer.starts_with("new-year-countdown.html is coming up in the browser now"), "{}", o.answer);
    assert!(o.answer.contains("nothing more to do"), "{}", o.answer);
    assert!(!o.answer.contains("is open"), "the window is not there yet: {}", o.answer);
}

#[test]
fn files_of_our_own_apps_open_in_them() {
    let a = apps();
    assert!(open("shot.PNG", PLAIN, Handler::ImageViewer, &a).unwrap().answer.contains("in Images"));
    assert!(open("notes.md", PLAIN, Handler::TextEditor, &a).unwrap().answer.contains("in the editor"));
    let doc = open("letter.docx", PLAIN, Handler::Desktop("yantrik-document-editor.desktop"), &a).unwrap();
    assert!(doc.answer.contains("in Documents"), "{}", doc.answer);
}

#[test]
fn a_pdf_opens_where_the_person_has_an_app_for_it_and_never_in_libreoffice() {
    let a = apps();
    assert!(open("bill.pdf", PLAIN, Handler::Desktop("evince.desktop"), &a).is_ok());
    assert!(open("bill.pdf", PLAIN, Handler::Browser, &a).is_ok());
    assert!(open("bill.pdf", PLAIN, Handler::Desktop("yantrik-libreoffice.desktop"), &a).is_err());
    assert!(open("bill.pdf", PLAIN, Handler::Desktop("gone.desktop"), &a).is_err(), "not installed: what it runs cannot be told");
}

#[test]
fn nothing_that_runs_is_ever_opened() {
    let a = apps();
    for file in [
        "x.desktop", "x.sh", "x.bash", "x.py", "x.pl", "x.rb", "x.php", "run.AppImage", "x.appimage", "x.exe", "x.bat", "x.jar",
        "x.zip", "x.tar", "x.gz", "x.tgz", "x.7z", "x.deb", "x.service", "x.command", "x.run", "x.bin", "x.so",
    ] {
        for handler in [Handler::TextEditor, Handler::Browser, Handler::Desktop("evince.desktop"), Handler::Desktop("yantrik-document-editor.desktop")] {
            assert!(open(file, PLAIN, handler, &a).is_err(), "{file} must not open");
        }
    }
    // The last extension is the file's type, whatever came before it.
    assert!(open("page.html.sh", PLAIN, Handler::Browser, &a).is_err());
    // A file the person's own account would run, whatever its name.
    let exec = FileFacts { regular: true, executable: true, linked: false };
    for file in ["page.html", "notes.txt", "a.png", "bill.pdf"] {
        let err = open(file, exec, Handler::Browser, &a).unwrap_err();
        assert!(err.contains("runs") || err.contains("run"), "{file}: {err}");
    }
}

#[test]
fn a_type_we_do_not_know_is_refused_in_one_sentence() {
    let a = apps();
    for file in ["README", "x.weird", "x.", ".html", "x.crdownload"] {
        let err = open(file, PLAIN, Handler::TextEditor, &a).unwrap_err();
        assert!(!err.contains('\n') && err.matches(". ").count() <= 1, "{file}: {err}");
        assert!(err.contains("nothing was opened"), "{file}: {err}");
    }
}

#[test]
fn only_a_regular_file_is_shown() {
    let a = apps();
    let dir = FileFacts { regular: false, executable: false, linked: false };
    assert!(open("site.html", dir, Handler::Browser, &a).is_err());
}

#[test]
fn the_media_player_and_apps_that_are_not_ours_are_not_started() {
    let a = apps();
    assert!(open("song.mp3", PLAIN, Handler::MediaPlayer, &a).is_err());
    assert!(open("a.docx", PLAIN, Handler::Desktop("evince.desktop"), &a).is_err(), "a document is for our own apps");
    assert!(open("a.docx", PLAIN, Handler::Desktop("yantrik-libreoffice.desktop"), &a).is_err());
}

#[test]
fn the_same_gate_as_showing_an_app() {
    let a = apps();
    let s = |f: &dyn Fn(Situation) -> Situation| decide("p.html", PLAIN, Handler::Browser, &f(turn(&a)));
    assert!(s(&|s| Situation { persons_turn: false, ..s }).unwrap_err().contains("Nobody asked"));
    for caller in [Caller::Companion, Caller::AttachedMind, Caller::OtherMind] {
        assert!(s(&|s| Situation { caller, persons_turn: false, ..s }).is_err());
    }
    assert!(s(&|s| Situation { caller: Caller::OtherMind, ..s }).is_err(), "a hand-off is not the person's ask");
    assert!(s(&|s| Situation { locked: true, ..s }).unwrap_err().contains("locked"));
    assert!(s(&|s| Situation { private: true, ..s }).unwrap_err().contains("Private mode"));
    assert!(s(&|s| Situation { shown_this_turn: MAX_PER_TURN, ..s }).is_err());
    assert!(s(&|s| Situation { shown_this_turn: MAX_PER_TURN - 1, ..s }).is_ok());
    assert!(s(&|s| Situation { caller: Caller::Companion, ..s }).is_ok());
}

#[test]
fn a_file_with_a_second_name_is_not_shown() {
    let a = apps();
    let linked = FileFacts { linked: true, ..PLAIN };
    let err = open("site.html", linked, Handler::Browser, &a).unwrap_err();
    assert!(err.contains("another name") && err.contains("nothing was opened"), "{err}");
    assert!(open("site.html", PLAIN, Handler::Browser, &a).is_ok());
}

#[test]
fn the_page_types_are_those_the_browser_opens_and_xml_is_not_one() {
    for t in PAGE_TYPES {
        assert!(BROWSER_GO_TYPES.contains(t), "{t} is opened by the browser");
        assert!(is_page(&format!("a{t}")) && is_page(&format!("A{}", t.to_uppercase())));
    }
    assert!(!is_page("a.xml") && !is_page("a.xhtml"), "they open in the editor, with no card");
    assert!(!is_page("a.png") && !is_page("a.pdf") && !is_page("a.txt"));
}

#[test]
fn what_would_run_is_judged_by_the_last_extension_and_the_execute_bit() {
    assert!(would_run("a.sh", PLAIN) && would_run("a.tar.gz", PLAIN) && would_run("A.DESKTOP", PLAIN));
    assert!(would_run("a.png", FileFacts { executable: true, ..PLAIN }));
    assert!(!would_run("a.html", PLAIN) && !would_run("LICENSE", PLAIN));
}

#[test]
fn the_page_types_are_the_types_of_the_one_table_the_three_readers_share() {
    let table = include_str!("../../yantrik-ipc-contracts/src/raised_calls.json");
    let types: Vec<String> = PAGE_TYPES.iter().map(|t| format!("\"{t}\"")).collect();
    assert!(table.contains(&format!("\"types\": [{}]", types.join(", "))), "{table}");
}

#[test]
fn a_percent_dot_or_an_invisible_character_makes_an_odd_name_and_a_plain_one_does_not() {
    for odd in ["a%2e.html", "a%2E.html", "index%2ehtml", "a\u{200b}.html", "a\u{202e}lmth.x", "a\u{feff}.html", "a\u{7}.html", "a\u{0}b.html", "~/site/a\u{200d}/x.html", "a\u{200c}b.txt", "a\nb.html", "a\u{fe0f}.html"] {
        assert!(odd_name(odd).is_some(), "{odd:?}");
    }
    for plain in ["new-year-countdown.html", "caf\u{e9}.html", "100% done.html", "a%20b.html", "a.b.c.svg", "~/site/index.html", "\u{65e5}\u{672c}.html",
        // Writing and emoji that need a character nobody sees.
        "\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}.txt", "I \u{2764}\u{fe0f} cats.html", "\u{1f469}\u{200d}\u{1f467}.png", "\u{915}\u{94d}\u{200d}\u{937}.html"] {
        assert_eq!(odd_name(plain), None, "{plain:?}");
    }
}

#[test]
fn the_cards_line_and_the_answer_say_what_a_served_page_is() {
    assert_eq!(PAGE_CARD_LINE, "Opens in your browser. The page can show the pictures beside it and can take you to another address by itself.");
    let a = apps();
    let page = open("site.html", PLAIN, Handler::Browser, &a).unwrap();
    assert!(page.answer.contains("The address lives until the desktop restarts, or until 16 newer pages were shown; then show it again."), "{}", page.answer);
    for (name, handler) in [("shot.png", Handler::ImageViewer), ("notes.md", Handler::TextEditor)] {
        assert!(!open(name, PLAIN, handler, &a).unwrap().answer.contains("address"), "{name} has no address");
    }
}
