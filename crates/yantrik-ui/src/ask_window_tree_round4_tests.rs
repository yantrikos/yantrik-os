//! Round 4 of #1513 (review R5, R6).

use super::*;

#[test]
fn a_terminal_is_never_offered_always() {
    // R5: by the program's name, and by the app id.
    for exe in ["/usr/bin/foot", "/usr/bin/alacritty", "/usr/bin/kitty", "/usr/bin/xterm", "/usr/bin/gnome-terminal", "/usr/bin/yantrik-terminal"] {
        assert!(!standing_ok(exe, &here()), "{exe}");
    }
    let mut w = world();
    w.model = Model::Online("Groq".into());
    w.exe = "/usr/bin/foot".into();
    w.answer = Answer::Always;
    let r = read(&w, "foot", "todo.txt", PID);
    assert_eq!((w.offered_always.get(), r.card()), (Some(false), "once"));
    assert!(w.remembered.borrow().is_empty());
    // A terminal behind another program's name is caught by its app id.
    let mut renamed = world();
    renamed.model = Model::Online("Groq".into());
    renamed.answer = Answer::Always;
    let r = read(&renamed, "org.wezfurlong.wezterm", "todo.txt", PID);
    assert_eq!((renamed.offered_always.get(), r.card()), (Some(false), "once"));
    // And a stored entry for a terminal is not believed.
    let mut stored = world();
    stored.model = Model::Online("Groq".into());
    stored.always = vec![(EXE.into(), "foot".into())];
    stored.answer = Answer::Local;
    assert_eq!(read(&stored, "foot", "todo.txt", PID), Reading::TitleBecause(Why::KeptLocal));
    assert!(standing_ok("/usr/bin/geany", &here()), "an ordinary program still stands");
}

#[test]
fn the_terminals_by_the_program_and_app_id_that_own_their_windows_are_never_offered_always() {
    // S1: the (exe, app id) pairs that really own the windows, not the launchers.
    let pairs = [
        ("/usr/libexec/gnome-terminal-server", "org.gnome.Terminal"),
        ("/usr/bin/ptyxis", "org.gnome.Ptyxis"),
        ("/usr/bin/kgx", "org.gnome.Console"),
        ("/usr/bin/ghostty", "com.mitchellh.ghostty"),
        ("/usr/bin/blackbox", "com.raggesilver.BlackBox"),
        ("/usr/bin/wezterm-gui", "org.wezfurlong.wezterm"),
        ("/usr/bin/st", "st-256color"),
        ("/usr/bin/urxvtd", "urxvt"),
        ("/usr/bin/mate-terminal", "mate-terminal"),
        ("/usr/bin/lxterminal", "lxterminal"),
        ("/usr/bin/qterminal", "qterminal"),
        ("/usr/bin/sakura", "sakura"),
        ("/usr/bin/terminology", "terminology"),
        ("/usr/bin/guake", "guake"),
    ];
    for (exe, app) in pairs {
        assert!(!standing_ok(exe, &here()), "{exe}");
        let mut w = world();
        w.model = Model::Online("Groq".into());
        w.exe = exe.into();
        w.answer = Answer::Always;
        let r = read(&w, app, "todo.txt", PID);
        assert_eq!((w.offered_always.get(), r.card()), (Some(false), "once"), "{exe} {app}");
        assert!(w.remembered.borrow().is_empty(), "{exe}");
    }
    // The card says why for each of them.
    assert!(crate::ask_window_card::words("org.gnome.Terminal", "Groq").1.contains("passwords and keys"));
    // Not a terminal: a name that only starts with one, with no dash.
    for exe in ["/usr/bin/stellarium", "/usr/bin/consolation", "/usr/bin/kittyhawk"] {
        assert!(standing_ok(exe, &here()), "{exe}");
    }
}

#[test]
fn the_browsers_and_runtimes_the_review_listed_are_not_standing() {
    // R6.
    let missed = [
        "/usr/lib/librewolf/librewolf", "/usr/lib/waterfox/waterfox", "/usr/lib/floorp/floorp", "/opt/zen/zen",
        "/opt/zen/zen-bin", "/opt/thorium-browser/thorium", "/usr/bin/epiphany", "/usr/bin/falkon", "/usr/bin/konqueror",
        "/opt/yandex/browser/yandex_browser", "/opt/nwjs/nw", "/usr/bin/love", "/usr/bin/godot", "/usr/lib/R/bin/exec/R",
        "/usr/bin/octave", "/usr/bin/wasmtime", "/usr/bin/wasmer", "/usr/bin/retroarch", "/usr/bin/dosbox",
    ];
    for exe in missed {
        assert!(!standing_ok(exe, &here()), "{exe}");
    }
    for exe in ["/usr/bin/geany", "/usr/bin/lovelace-notes", "/usr/bin/rawtherapee", "/usr/bin/zenith"] {
        assert!(standing_ok(exe, &here()), "{exe}");
    }
}
