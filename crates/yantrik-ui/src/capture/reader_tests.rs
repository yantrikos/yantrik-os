//! Where the shell hooks the reader to the lock and to Private mode, checked where they stand.

/// The text of the function that starts at `signature` in `source`: up to the first `}` in the
/// first column.
fn body<'a>(source: &'a str, signature: &str) -> &'a str {
    source.split(signature).nth(1).and_then(|rest| rest.split("\n}\n").next()).unwrap_or_else(|| panic!("{signature} is not in the source"))
}

/// The one-line hooks have no way to be run in a test; they are checked where they stand. The
/// hook is the line at the top level of its function: not inside an `if`, whatever else the
/// function has before it or around it.
const HOOK: &str = "crate::capture::reader::forget();";

fn at_top_level(function: &str) -> Option<usize> {
    function.lines().position(|line| line.trim() == HOOK && line.starts_with("    ") && !line.starts_with("     "))
}

#[test]
fn private_mode_ends_the_reader_whichever_way_it_goes() {
    let enforce = body(include_str!("../private_mode.rs"), "pub fn enforce");
    assert!(at_top_level(enforce).is_some(), "forget runs whether Private mode went on or off: at the top of `enforce`, not inside an `if`");
}

#[test]
fn the_lock_ends_the_reader_before_it_can_return_early() {
    // `start_client` is what every lock goes through: `engage` from the UI thread, and the sleep
    // watcher's own lock without it (#1606).
    let start = body(include_str!("../session_lock.rs"), "fn start_client");
    let hook = at_top_level(start).expect("locking ends the reader, at the top of `start_client`");
    let early = start.lines().position(|line| line.contains("RUNNING.swap(")).expect("the early return");
    assert!(hook < early, "a second lock, while a client runs, ends the reader too");
}

#[test]
fn the_shells_own_lock_screen_is_noted_when_it_goes_up_and_when_it_goes_away() {
    let callbacks = include_str!("../wire/callbacks.rs");
    let up = &callbacks[callbacks.find("ui.on_lock_screen(").expect("the lock callback")..];
    let up = up.split("\n    });\n").next().unwrap_or(up);
    assert!(up.contains("crate::session_lock::screen_up();"), "the lock screen going up is noted");
    assert!(body(callbacks, "\nfn unlocked(").contains("crate::session_lock::screen_down();"), "and going away");
}

#[test]
fn the_minds_the_shell_lists_pass_through_the_note_of_who_is_attached() {
    let publish = body(include_str!("../wire/harness.rs"), "\nfn publish(");
    assert!(publish.contains("crate::capture::reader_minds::noted(host.list())"));
}
