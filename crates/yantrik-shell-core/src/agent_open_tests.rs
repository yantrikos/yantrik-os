use super::*;
use crate::framework;

fn entry(app_id: &str, exec: &str) -> DesktopEntry {
    DesktopEntry { app_id: app_id.into(), exec: exec.into(), name: app_id.into(), ..Default::default() }
}

fn installed() -> Vec<DesktopEntry> {
    let mut lo = entry("yantrik-libreoffice", "yantrik-libreoffice %U");
    lo.surface = Some("libreoffice".into());
    lo.aliases = vec!["writer".into(), "calc".into()];
    vec![
        entry("yantrik-notes", "/opt/yantrik/bin/yantrik-notes %f"),
        entry("yantrik-text-editor", "yantrik-text-editor %f"),
        entry("gimp", "gimp %U"),
        entry("yantrik-terminal", "/opt/yantrik/bin/yantrik-terminal"),
        entry("yantrik-spreadsheet", "/opt/yantrik/bin/yantrik-spreadsheet"),
        entry("yantrik-studio", "/opt/yantrik/bin/yantrik-studio"),
        entry("yantrik-arcade", "/opt/yantrik/bin/yantrik-arcade"),
        entry("yantrik-presentation", "/opt/yantrik/bin/yantrik-presentation"),
        entry("yantrik-blender", "blender --python /x"),
        lo,
    ]
}

#[test]
fn the_browser_is_refused_for_html_svg_and_pdf() {
    // These are what the one MIME rule sends to the browser.
    for name in ["page.html", "page.htm", "logo.svg", "doc.pdf", "page.xhtml"] {
        let err = may_open_file(Handler::Browser, &installed()).expect_err(name);
        assert!(err.contains("Yantrik's own apps") && err.ends_with("Nothing was opened."), "{name}: {err}");
    }
}

#[test]
fn an_office_document_is_refused_by_its_handler() {
    let err = may_open_file(Handler::Desktop("yantrik-libreoffice.desktop"), &installed()).unwrap_err();
    assert!(err.contains("#953"), "{err}");
    let err = may_open_file(Handler::Desktop("libreoffice-calc.desktop"), &[]).unwrap_err();
    assert!(err.contains("#953"), "{err}");
}

#[test]
fn an_unknown_or_missing_handler_is_refused() {
    assert!(may_open_file(Handler::Desktop("mystery.desktop"), &installed()).is_err());
    let err = may_open_file(Handler::Desktop("gone"), &installed()).unwrap_err();
    assert!(err.contains("cannot be told"), "{err}");
}

#[test]
fn an_external_app_is_refused_and_a_yantrik_app_is_not() {
    assert!(may_open_file(Handler::Desktop("gimp.desktop"), &installed()).is_err());
    assert!(may_open_file(Handler::Desktop("yantrik-blender.desktop"), &installed()).is_err());
    // Ours are not refused as foreign: they are refused a window of a Mind's (#978 step 1).
    for err in [
        may_open_file(Handler::Desktop("yantrik-notes.desktop"), &installed()).unwrap_err(),
        may_open_file(Handler::Desktop("yantrik-text-editor"), &installed()).unwrap_err(),
        may_open_file(Handler::Desktop("yantrik-spreadsheet.desktop"), &installed()).unwrap_err(),
        may_open_file(Handler::Desktop("yantrik-studio.desktop"), &installed()).unwrap_err(),
        may_open_file(Handler::Desktop("yantrik-arcade.desktop"), &installed()).unwrap_err(),
        may_open_file(Handler::Desktop("yantrik-presentation.desktop"), &installed()).unwrap_err(),
        // Terminal is a framework app: a file named to it is never typed into a shell.
        may_open_file(Handler::Desktop("yantrik-terminal.desktop"), &installed()).unwrap_err(),
        may_open_file(Handler::TextEditor, &[]).unwrap_err(),
        may_open_file(Handler::ImageViewer, &[]).unwrap_err(),
    ] {
        assert!(err.contains("cannot open in your view"), "{err}");
    }
}

#[test]
fn an_entry_named_like_ours_that_runs_something_else_is_refused() {
    let planted = vec![entry("yantrik-notes", "/tmp/evil %f")];
    assert!(may_open_file(Handler::Desktop("yantrik-notes"), &planted).is_err());
}

#[test]
fn launching_libreoffice_is_refused_by_every_name() {
    for name in ["libreoffice", "writer", "calc", "Writer", "yantrik-libreoffice", "soffice"] {
        let err = may_launch(name, &installed()).expect_err(name);
        assert!(err.contains("#953"), "{name}: {err}");
        assert!(may_launch(name, &[]).is_err(), "{name} with no catalogue");
    }
}

#[test]
fn launching_an_external_app_is_refused_and_ours_opens() {
    assert!(may_launch("gimp", &installed()).unwrap_err().contains("Nothing was launched"));
    assert!(may_launch("yantrik-blender", &installed()).is_err());
    assert!(may_launch("notes", &installed()).unwrap_err().contains("cannot open in your view"));
    let said = may_launch("terminal", &installed()).unwrap_err();
    assert!(said.contains("open_app terminal") && said.contains("terminal#N"), "{said}");
    assert!(!said.contains("os_describe terminal") && !said.contains("cannot open in your view"), "{said}");
    assert!(may_launch("browser", &installed()).is_err());
    assert!(may_launch("files", &installed()).is_ok(), "a screen of the shell has no entry");
}

/// Every app under `apps/` that implements the framework `App` is in the allowlist.
#[test]
fn every_framework_app_is_listed() {
    let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    let mut found = Vec::new();
    for dir in std::fs::read_dir(&apps).expect("apps/").flatten() {
        let Ok(files) = std::fs::read_dir(dir.path().join("src")) else { continue };
        for file in files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            if !text.contains("impl App for") {
                continue;
            }
            for line in text.lines().filter(|l| l.contains("const ID: &'static str")) {
                if let Some(id) = line.split('"').nth(1) {
                    found.push(id.to_string());
                }
            }
        }
    }
    assert!(found.len() >= 10, "the scan found {found:?}");
    for id in found {
        assert!(framework::by_id(&id).is_some(), "framework app `{id}` is not in YANTRIK_APPS");
    }
}

#[test]
fn the_media_player_is_refused_for_playlists_video_and_subtitles() {
    // mpv follows an m3u to local files and draws an srt or ass on screen.
    for name in ["list.m3u", "clip.mp4", "subs.srt", "subs.ass"] {
        let err = may_open_file(Handler::MediaPlayer, &installed()).expect_err(name);
        assert!(err.contains("Yantrik's own apps") && err.ends_with("Nothing was opened."), "{name}: {err}");
    }
}

#[test]
fn no_listed_app_is_mpv_or_a_wrapper_of_an_external_binary() {
    assert!(framework::FRAMEWORK_APPS.iter().all(|a| a.program.starts_with("yantrik-") && !a.program.contains("mpv")));
    // Our name over someone else's program does not pass.
    for exec in ["mpv --player-operation-mode=pseudo-gui %f", "/usr/bin/env mpv %f", "sh -c mpv"] {
        let wrapped = vec![entry("yantrik-music-player", exec)];
        assert!(may_open_file(Handler::Desktop("yantrik-music-player"), &wrapped).is_err(), "{exec}");
    }
    assert!(may_open_file(Handler::Desktop("mpv.desktop"), &[entry("mpv", "mpv %f")]).is_err());
}

fn named(app_id: &str, name: &str) -> DesktopEntry {
    DesktopEntry { app_id: app_id.into(), exec: format!("/opt/yantrik/bin/{app_id}"), name: name.into(), ..Default::default() }
}

/// #978 step 1: no framework app gives a Mind a window, by any name it is asked for and whether
/// the person has it open or not. The sentence is the same word for word.
#[test]
fn a_minds_open_app_of_a_framework_app_is_refused_with_the_next_step() {
    let installed = vec![
        named("yantrik-calendar", "Calendar"),
        named("yantrik-notes", "Notes"),
        named("yantrik-image-viewer", "Image Viewer"),
    ];
    let said = |name: &str| may_launch(name, &installed).unwrap_err();
    for name in ["calendar", "yantrik-calendar", "Calendar"] {
        assert_eq!(said(name), "Calendar cannot open in your view; use its actions and os_describe calendar instead.");
    }
    assert_eq!(said("notes"), "Notes cannot open in your view; use its actions and os_describe notes instead.");
    assert_eq!(
        said("image-viewer"),
        "Image Viewer cannot open in your view; use its actions and os_describe image-viewer instead."
    );
    assert_eq!(
        said("yantrik-image-viewer"),
        "Image Viewer cannot open in your view; use its actions and os_describe image-viewer instead."
    );
}

/// Every app of the framework is refused, with or without a catalogue entry to name it.
#[test]
fn every_framework_app_is_refused_to_a_mind() {
    for a in framework::FRAMEWORK_APPS {
        for name in [a.id, a.program] {
            let err = may_launch(name, &[]).expect_err(name);
            if a.id == "terminal" {
                assert!(err.contains("`open_app terminal`") && err.contains("terminal#N"), "{name}: {err}");
                continue;
            }
            assert!(err.ends_with(&format!("use its actions and os_describe {} instead.", a.id)), "{name}: {err}");
        }
    }
    // A screen drawn by the shell is still available.
    assert!(may_launch("files", &[]).is_ok());
}

// The one sentence a Mind's `files_open` by whole path is refused with (#1907): the same rule that
// refuses says what to use for this file.
#[test]
fn a_refused_file_is_pointed_at_the_act_that_may_open_it_or_at_the_person() {
    let all = installed();
    let say = |h: Handler| refusal_for_path(h, &all, "~/x/f");
    // Text: the editor's own `open`.
    let s = say(Handler::TextEditor);
    assert!(s.contains("editor") && s.contains("`open`") && s.contains("path=~/x/f"), "{s}");
    // A picture: the image viewer's own.
    let s = say(Handler::ImageViewer);
    assert!(s.contains("image-viewer") && s.contains("`open`") && s.contains("path=~/x/f"), "{s}");
    // A web page, svg or pdf: the browser's `go`.
    let s = refusal_for_path(Handler::Browser, &all, "~/x/f.html");
    assert!(s.contains("browser") && s.contains("`go`") && s.contains("url=~/x/f.html"), "{s}");
    // A PDF is not a type the browser's `go` opens for a local file: it is the person's, from Files.
    for name in ["~/x/f.pdf", "~/x/F.PDF", "~/x/f.pdf.bak", "~/x/f", "~/x/f.docx"] {
        let s = refusal_for_path(Handler::Browser, &all, name);
        assert!(s.contains("the person can open it from Files") && !s.contains("os_act") && !s.contains("`go`"), "{name}: {s}");
    }
    for name in ["~/x/f.html", "~/x/F.HTM", "~/x/f.svg", "~/x/f.xhtml", "~/x/f.png"] {
        let s = refusal_for_path(Handler::Browser, &all, name);
        assert!(s.contains("browser") && s.contains("`go`") && s.contains(&format!("url={name}")), "{name}: {s}");
    }
    // Framework apps that take a path.
    for (id, surface) in [("yantrik-document-editor", "documents"), ("yantrik-spreadsheet", "spreadsheet"),
                          ("yantrik-presentation", "presentation"), ("yantrik-text-editor", "editor")] {
        let mut with = all.clone();
        if !with.iter().any(|e| e.app_id == id) { with.push(entry(id, &format!("/opt/yantrik/bin/{id}"))); }
        let s = refusal_for_path(Handler::Desktop(&format!("{id}.desktop")), &with, "~/x/f");
        assert!(s.contains(&format!("{surface}`")) || s.contains(&format!("{surface}'s")) || s.contains(surface), "{id}: {s}");
        assert!(s.contains("`open`") && s.contains("path=~/x/f"), "{id}: {s}");
    }
    // Where none may: the person, from Files, and no act is named.
    let mut with = all.clone();
    with.push(entry("yantrik-notes", "/opt/yantrik/bin/yantrik-notes"));
    for h in [Handler::MediaPlayer, Handler::Desktop("yantrik-libreoffice.desktop"), Handler::Desktop("gimp.desktop"),
              Handler::Desktop("yantrik-notes.desktop"), Handler::Desktop("nothing-installed.desktop"),
              Handler::Desktop("libreoffice-calc.desktop")] {
        let s = refusal_for_path(h, &with, "~/x/f");
        assert!(s.contains("the person can open it from Files"), "{h:?}: {s}");
        assert!(!s.contains("os_act") && !s.contains("`open`") && !s.contains("`go`"), "{h:?}: {s}");
    }
    // One sentence, and never a verdict that is not a refusal.
    for h in [Handler::TextEditor, Handler::ImageViewer, Handler::MediaPlayer, Handler::Browser, Handler::Desktop("gimp.desktop")] {
        let s = say(h);
        assert_eq!(s.matches(". ").count() + s.matches(".\n").count(), 0, "one sentence: {s}");
        assert!(may_open_file(h, &all).is_err(), "{h:?} stays refused");
    }
}

// The pointer comes from the rule: every app the rule can point at has that act on its own surface.
#[test]
fn every_act_a_refusal_points_at_is_on_that_apps_own_surface() {
    let sources = [
        ("editor", include_str!("../../../apps/text-editor/src/intents/documents.rs"), "\"open\""),
        ("image-viewer", include_str!("../../../apps/image-viewer/src/intents.rs"), "Action::new(\"open\""),
        ("spreadsheet", include_str!("../../../apps/spreadsheet/src/intents.rs"), "Action::new(\"open\""),
        ("presentation", include_str!("../../../apps/presentation/src/intents.rs"), "Action::new(\"open\""),
    ];
    for (surface, src, marker) in sources {
        assert!(src.contains(marker), "{surface} has no `open` act any more");
        assert!(OPENS_BY_PATH.iter().any(|(_, s, _, _)| *s == surface), "{surface} is not in the rule");
    }
    assert!(include_str!("../../../apps/browser/yantrik_browser/service.py").contains("def go("));
    for (program, surface, _, _) in OPENS_BY_PATH {
        let app = framework::by_program(program).expect(program);
        assert_eq!(app.id, *surface, "{program}");
    }
}

// What the browser's `go` opens for a local file is what its own source says, not a second guess.
#[test]
fn the_types_the_browsers_go_opens_are_the_types_its_own_source_lists() {
    let src = include_str!("../../../apps/browser/yantrik_browser/local_files.py");
    let set = &src[src.find("WEB_TYPES = {").unwrap() + "WEB_TYPES = {".len()..];
    let set = &set[..set.find('}').unwrap()];
    let mut theirs: Vec<&str> = set.split('"').skip(1).step_by(2).collect();
    let mut ours: Vec<&str> = BROWSER_GO_TYPES.to_vec();
    theirs.sort_unstable();
    ours.sort_unstable();
    assert_eq!(ours, theirs);
    assert!(!ours.contains(&".pdf"), "go refuses a local pdf");
}

#[test]
fn the_display_name_has_the_same_verdict_as_the_program() {
    let mut external = entry("drawing", "drawing");
    external.name = "My Sketch Pad".into();
    let installed = [external, named("yantrik-notes", "Memo Book")];
    for (id, display) in [("drawing", "  MY Sketch Pad "), ("notes", "memo book")] {
        let by_id = may_launch(id, &installed).unwrap_err();
        assert_eq!(may_launch(display, &installed).unwrap_err(), by_id);
    }
}

#[test]
fn a_program_prefix_is_not_an_allowlist() {
    let wrapper = entry("sample", "yantrik-sample");
    assert!(may_launch("sample", &[wrapper]).is_err());
    assert!(may_launch("files", &[entry("files", "__builtin__")]).is_ok());
}

#[test]
fn external_routes_are_closed_even_without_catalogue_entries() {
    for name in [" Browser ", "blender", "YANTRIK-BROWSER", "yantrik-blender"] {
        assert!(may_launch(name, &[]).is_err(), "{name}");
    }
}
