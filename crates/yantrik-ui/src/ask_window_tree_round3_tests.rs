//! Round 3 of #1513 (review N2, N3, N4, N8).

use super::*;
use serde_json::json;

const OTHER_NS: &str = "mnt:[4026532263]";

#[test]
fn a_program_in_another_mount_namespace_is_not_standing_even_when_its_root_reads_slash() {
    // N2: `pivot_root` (bwrap, podman, snap, Flatpak) leaves `/proc/<pid>/root` as `/`.
    let exe = "/usr/bin/notepad-thing";
    let ns = Some("mnt:[4026531832]");
    let at = |root, mnt, own| Place { root, mnt, own_mnt: own };
    assert!(standing_ok(exe, &at(Some("/"), ns, ns)));
    assert!(!standing_ok(exe, &at(Some("/"), Some(OTHER_NS), ns)), "another namespace");
    assert!(!standing_ok(exe, &at(Some("/"), None, ns)), "its namespace cannot be read");
    assert!(!standing_ok(exe, &at(Some("/"), ns, None)), "ours cannot be read");
    assert!(!standing_ok(exe, &at(Some("/"), None, None)), "neither is not the same");
    assert!(!standing_ok(exe, &at(Some("/proc/1/root"), ns, ns)), "a chroot");
    // In the flow: the card is told "Always" is not on offer, and an "Always" answer keeps nothing.
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.mnt = Some(OTHER_NS.into());
    w.answer = Answer::Always;
    let r = read(&w, "notepad", "todo.txt", PID);
    assert_eq!((w.offered_always.get(), r.card()), (Some(false), "once"));
    assert!(w.remembered.borrow().is_empty());
    // A stored entry is not believed for it either.
    let mut stored = world();
    stored.model = Model::Online("Groq".into());
    stored.mnt = Some(OTHER_NS.into());
    stored.always = vec![(EXE.into(), "notepad".into())];
    stored.answer = Answer::Local;
    assert_eq!(read(&stored, "notepad", "todo.txt", PID), Reading::TitleBecause(Why::KeptLocal));
    // Its namespace unreadable, or ours.
    let mut unreadable = world();
    unreadable.model = Model::Online("Groq".into());
    unreadable.mnt = None;
    read(&unreadable, "notepad", "todo.txt", PID);
    assert_eq!(unreadable.offered_always.get(), Some(false));
    let mut ours = world();
    ours.model = Model::Online("Groq".into());
    ours.own_mnt = None;
    read(&ours, "notepad", "todo.txt", PID);
    assert_eq!(ours.offered_always.get(), Some(false));
}

#[test]
fn runtimes_and_browsers_of_every_class_are_not_standing() {
    // N3: the names the review probed, one class at a time.
    let classes: &[(&str, &[&str])] = &[
        ("interpreters", &["/usr/bin/pypy3", "/usr/bin/pypy", "/usr/bin/julia", "/usr/bin/Rscript", "/usr/bin/pwsh", "/usr/bin/sbcl", "/usr/bin/erl", "/usr/lib/erlang/erts/bin/beam.smp"]),
        ("toolkit shells", &["/usr/bin/wish8.6", "/usr/bin/tclsh8.6", "/usr/bin/qml", "/usr/bin/qmlscene"]),
        ("emulators", &["/usr/bin/box64", "/usr/bin/box86", "/usr/bin/FEXInterpreter", "/usr/bin/fex"]),
        ("dialog tools", &["/usr/bin/zenity", "/usr/bin/yad", "/usr/bin/kdialog"]),
        ("browsers", &["/opt/google/chrome/chrome", "/usr/lib/chromium/chromium", "/usr/lib/firefox/firefox", "/opt/microsoft/msedge/msedge", "/opt/brave.com/brave/brave", "/opt/vivaldi/vivaldi", "/usr/lib/opera/opera"]),
        ("renamed interpreters", &["/home/p/bin/mypython", "/usr/bin/x86_64-linux-gnu-python3"]),
    ];
    for (class, exes) in classes {
        for exe in *exes {
            assert!(!standing_ok(exe, &here()), "{class}: {exe}");
        }
    }
    // An ordinary program next to them still stands.
    for exe in ["/usr/bin/geany", "/usr/bin/notepad-thing", "/usr/bin/julius-reader"] {
        assert!(standing_ok(exe, &here()), "{exe}");
    }
}

#[test]
fn an_always_for_a_browser_app_covers_neither_the_browser_nor_other_apps() {
    // N3: a Chrome PWA is not offered "Always", and the pair is the key.
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.exe = "/opt/google/chrome/chrome".into();
    w.answer = Answer::Always;
    let r = read(&w, "chrome-mail-Default", "todo.txt", PID);
    assert_eq!((w.offered_always.get(), r.card()), (Some(false), "once"));
    assert!(w.remembered.borrow().is_empty());
    // An entry for the pair (program, app id) does not stand for another app id on the program.
    let mut pair = world();
    pair.model = Model::Online("Groq".into());
    pair.always = vec![(EXE.into(), "notepad".into())];
    pair.answer = Answer::Local;
    assert_eq!(read(&pair, "notepad", "todo.txt", PID).card(), "always");
    assert_eq!(read(&pair, "another-id", "todo.txt", PID), Reading::TitleBecause(Why::KeptLocal));
    // An empty app id is no key.
    let mut empty = world();
    empty.model = Model::Online("Groq".into());
    empty.answer = Answer::Always;
    let r = read(&empty, " ", "todo.txt", PID);
    assert_eq!((empty.offered_always.get(), r.card()), (Some(false), "once"));
    // What is remembered is the pair.
    let mut ok = world();
    ok.model = Model::Online("Groq".into());
    ok.answer = Answer::Always;
    read(&ok, "notepad", "todo.txt", PID);
    assert_eq!(*ok.remembered.borrow(), vec![(EXE.to_string(), "notepad".to_string())]);
}

/// A reply of 82 elements: 81 lines of 100 bytes and a last line of `last` bytes. Joined with the
/// 81 newlines between them they are `JOINED + last` bytes.
fn reply_of(last: usize) -> Value {
    let line = |len: usize| json!({ "role": "text", "name": "n".repeat(len - "text: ".len()) });
    let mut elements: Vec<Value> = (0..81).map(|_| line(100)).collect();
    elements.push(line(last));
    json!({ "summary": "s", "elements": elements, "secrets_left_out": 0, "cut": false })
}

const JOINED: usize = 81 * 100 + 81;

#[test]
fn a_text_just_over_the_bound_is_a_cut_tree() {
    // N4 / R3: `cap` keeps the 81 whole lines (8180 bytes) and appends a line of its own (about
    // 47 bytes), so for a last line of up to about 46 bytes the cut text is not shorter than the
    // whole. Only the byte count tells it was cut.
    for last in [7, 11] {
        let Some(Reading::Tree { cut, elements_text, .. }) = shape(&reply_of(last), "not asked", "a") else { panic!("{last}") };
        assert_eq!(elements_text.len(), JOINED + last, "the whole text, uncut");
        assert!(!cut, "{} bytes fit", JOINED + last);
    }
    for last in [12, 13, 20, 30, 46] {
        let joined = JOINED + last;
        assert!(joined > MOST_STATE);
        let Some(Reading::Tree { cut, elements_text, .. }) = shape(&reply_of(last), "not asked", "a") else { panic!("{last}") };
        assert!(elements_text.len() >= joined, "{joined} bytes: the text is {}, so it sits in the band", elements_text.len());
        assert!(cut, "{joined} bytes do not fit, though the text is no shorter ({})", elements_text.len());
    }
}

#[test]
fn an_exe_that_cannot_be_read_gives_the_title_and_never_asks() {
    // N8: documented behaviour, pinned.
    let mut w = world();
    w.model = Model::Online("Groq".into());
    let exe_of = |_: i32| None;
    let r = {
        let w = &w;
        let (windows, now) = (|| w.windows.clone(), || w.now.clone());
        let describe = |_: &str| -> Result<Value, String> { panic!("described a window whose program is unknown") };
        let (uid_of, root_of, mnt_of) = (|_: i32| w.uid, |_: i32| w.root.clone(), |_: i32| w.mnt.clone());
        let (model, always) = (|| w.model.clone(), |_: &str, _: &str| false);
        let ask = |_: &str, _: bool| -> Answer { panic!("asked about a window whose program is unknown") };
        let remember = |_: &str, _: &str| panic!("kept a program that is unknown");
        read_foreign("notepad", "todo.txt", PID, &Env {
            private_mode: false,
            private_list: &w.list,
            own_uid: ME,
            uid_of: &uid_of,
            exe_of: &exe_of,
            root_of: &root_of,
            mnt_of: &mnt_of,
            own_mnt: w.own_mnt.clone(),
            windows: &windows,
            now: &now,
            describe: &describe,
            model: &model,
            always: &always,
            ask: &ask,
            remember: &remember,
        })
    };
    assert_eq!(r, Reading::TitleBecause(Why::NotProved));
}
