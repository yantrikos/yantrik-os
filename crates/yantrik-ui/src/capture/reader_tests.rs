//! The kept reader, against stand-ins that behave the ways a reader can.

use super::*;

/// A stand-in reader: a shell that does `script` for each request line it is sent.
fn stand_in(script: &'static str) -> impl FnOnce() -> Command {
    move || {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        cmd
    }
}

/// Takes the request's `id` out of the line in `$line`, into `$id`.
macro_rules! take_id {
    () => {
        r#"id=${line#*\"id\":}; id=${id%%[,\}]*};"#
    };
}

/// Answers every request, with its id and its own process id, so a test can tell one reader
/// from the next.
const ANSWERS: &str = concat!("while read line; do ", take_id!(), r#" echo "{\"id\": $id, \"lines\": [], \"pid\": $$}"; done"#);

/// Ask as a read that began now.
fn ask(keeper: &Keeper, command: impl FnOnce() -> Command, limit: Duration) -> Result<serde_json::Value, String> {
    keeper.ask(command, &look(), limit, keeper.epoch())
}

fn look() -> serde_json::Value {
    serde_json::json!({ "image": "/nowhere.ppm", "space": "desktop" })
}

const SOON: Duration = Duration::from_secs(5);

#[test]
fn the_reader_is_started_once_and_asked_again() {
    let keeper = Keeper::default();
    let first = ask(&keeper, stand_in(ANSWERS), SOON).expect("an answer");
    let second = ask(&keeper, || unreachable!("a reader is already running"), SOON).expect("an answer");
    assert!(first["pid"].is_u64());
    assert_eq!(first["pid"], second["pid"], "the same reader answered both");
    keeper.forget();
}

#[test]
fn a_reader_that_does_not_answer_in_time_is_ended_and_the_next_read_starts_another() {
    let keeper = Keeper::default();
    let err = ask(&keeper, stand_in("exec sleep 60"), Duration::from_millis(200)).unwrap_err();
    assert!(err.contains("did not finish"), "{err}");
    assert!(held(&keeper.kept).is_none(), "the late reader is not kept");
    let answer = ask(&keeper, stand_in(ANSWERS), SOON).expect("a new reader answers");
    assert!(answer["pid"].is_u64());
    keeper.forget();
}

#[test]
fn a_reader_that_stops_is_replaced_by_the_next_read() {
    let keeper = Keeper::default();
    let err = ask(&keeper, stand_in("read line; exit 0"), SOON).unwrap_err();
    assert!(err.contains("stopped before it answered"), "{err}");
    assert!(ask(&keeper, stand_in(ANSWERS), SOON).is_ok());
    keeper.forget();
}

/// The reader left by itself (it does after two minutes unasked): the next read starts one.
#[test]
fn a_reader_that_left_by_itself_is_started_again() {
    let keeper = Keeper::default();
    let once = concat!("read line; ", take_id!(), r#" echo "{\"id\": $id, \"lines\": [], \"pid\": $$}""#);
    let first = ask(&keeper, stand_in(once), SOON).expect("an answer");
    // It has answered once and exited. Give it a moment to be gone.
    std::thread::sleep(Duration::from_millis(200));
    let second = ask(&keeper, stand_in(ANSWERS), SOON).expect("an answer from a new reader");
    assert_ne!(first["pid"], second["pid"]);
    keeper.forget();
}

#[test]
fn forgetting_ends_the_reader_and_the_next_read_starts_a_new_one() {
    let keeper = Keeper::default();
    let first = ask(&keeper, stand_in(ANSWERS), SOON).expect("an answer");
    keeper.forget();
    let second = ask(&keeper, stand_in(ANSWERS), SOON).expect("an answer");
    assert_ne!(first["pid"], second["pid"], "what the first one remembered went with it");
    keeper.forget();
}

/// The screen locks, or the person goes private, while a read is running: forgetting does not
/// wait for the read, and the read does not come back with an answer.
#[test]
fn forgetting_does_not_wait_for_a_read_in_flight_and_that_read_fails() {
    let keeper = std::sync::Arc::new(Keeper::default());
    let reading = {
        let keeper = std::sync::Arc::clone(&keeper);
        std::thread::spawn(move || ask(&keeper, stand_in("exec sleep 60"), Duration::from_secs(30)))
    };
    // Until the read has started its reader there is nothing to forget.
    let started = std::time::Instant::now();
    while held(&keeper.child).is_none() && started.elapsed() < SOON {
        std::thread::sleep(Duration::from_millis(10));
    }
    let asked = std::time::Instant::now();
    keeper.forget();
    assert!(asked.elapsed() < Duration::from_secs(1), "forgetting returned at once");
    let err = reading.join().expect("the reading thread").unwrap_err();
    assert!(err.contains("stopped before it answered"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(10), "the read ended when its reader did, not at its limit");
}

#[test]
fn an_answer_that_is_an_error_is_an_error_and_the_reader_stays() {
    let keeper = Keeper::default();
    let refuses = concat!("while read line; do ", take_id!(), r#" echo "{\"id\": $id, \"error\": \"cannot read /nowhere.ppm\"}"; done"#);
    let err = ask(&keeper, stand_in(refuses), SOON).unwrap_err();
    assert!(err.contains("cannot read /nowhere.ppm"), "{err}");
    assert!(held(&keeper.kept).is_some(), "a reader that refused one image is still a reader");
    keeper.forget();
}

#[test]
fn a_reader_that_cannot_be_started_says_so() {
    let keeper = Keeper::default();
    let err = ask(&keeper, || Command::new("/nonexistent/yantrik-ocr"), SOON).unwrap_err();
    assert!(err.contains("could not start the text reader"), "{err}");
}

#[test]
fn the_desktops_reader_is_told_to_serve_and_when_to_leave() {
    let cmd = serving(Path::new("/opt/yantrik/bin/yantrik-ocr"));
    let args: Vec<_> = cmd.get_args().map(|arg| arg.to_string_lossy().to_string()).collect();
    assert_eq!(args, ["--idle-secs", "120", "--serve"]);
}

/// Anything else on the reader's output, however it is shaped, is not the answer.
#[test]
fn a_stray_line_on_the_readers_output_is_never_taken_for_an_answer() {
    let keeper = Keeper::default();
    let strays = concat!(
        "while read line; do ",
        take_id!(),
        r#" echo "Processing group 1"; echo '{"id": 0, "lines": ["somebody else"], "pid": 0}'; echo "{\"id\": $id, \"lines\": [], \"pid\": $$, \"n\": $id}"; done"#
    );
    let first = ask(&keeper, stand_in(strays), SOON).expect("an answer");
    let second = ask(&keeper, || unreachable!("running"), SOON).expect("an answer");
    assert_eq!(first["lines"], serde_json::json!([]), "not the other asker's lines");
    assert_ne!(first["n"], second["n"], "each answer is its own request's");
    assert_eq!(second["n"].as_u64(), first["n"].as_u64().map(|n| n + 1));
    keeper.forget();
}

/// A reader that exits by itself is collected at once, not at the next read.
#[test]
fn a_reader_that_left_by_itself_does_not_stay_a_zombie() {
    let keeper = Keeper::default();
    let once = concat!("read line; ", take_id!(), r#" echo "{\"id\": $id, \"lines\": [], \"pid\": $$}""#);
    let answer = ask(&keeper, stand_in(once), SOON).expect("an answer");
    let proc = format!("/proc/{}", answer["pid"]);
    let started = std::time::Instant::now();
    while Path::new(&proc).exists() && started.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!Path::new(&proc).exists(), "{proc} is still there (a zombie keeps its entry)");
    keeper.forget();
}

/// The reader left in the instant before the request reached it: the read is tried once more.
#[test]
fn a_reader_that_left_as_it_was_asked_is_replaced_and_the_read_goes_through() {
    let keeper = Keeper::default();
    // Answers the first request, and ends on the second without answering it.
    let one_then_gone = concat!("read line; ", take_id!(), r#" echo "{\"id\": $id, \"lines\": [], \"pid\": $$}"; read line; exit 0"#);
    let first = ask(&keeper, stand_in(one_then_gone), SOON).expect("an answer");
    let second = ask(&keeper, stand_in(ANSWERS), SOON).expect("the read goes to a new reader");
    assert_ne!(first["pid"], second["pid"]);
    keeper.forget();
}

#[test]
fn a_reader_that_cannot_answer_twice_in_a_row_fails_the_read() {
    let keeper = Keeper::default();
    let err = ask(&keeper, stand_in("read line; exit 0"), SOON).unwrap_err();
    assert!(err.contains("stopped before it answered"), "{err}");
}

/// The lock, or Private mode, comes after the read was asked for and before its reader starts.
#[test]
fn a_forget_before_the_reader_starts_fails_the_read_and_leaves_no_reader() {
    let keeper = Keeper::default();
    let epoch = keeper.epoch();
    keeper.forget();
    let err = keeper.ask(|| unreachable!("no reader is started for a read that was forgotten"), &look(), SOON, epoch).unwrap_err();
    assert!(err.contains("nothing was read"), "{err}");
    assert!(held(&keeper.kept).is_none() && held(&keeper.child).is_none(), "no reader was left");
    // A read asked for after it is a new read.
    assert!(ask(&keeper, stand_in(ANSWERS), SOON).is_ok());
    keeper.forget();
}

/// The reader answered, and then the screen locked: the answer is of what was on screen before.
#[test]
fn a_forget_after_the_answer_arrived_still_fails_the_read() {
    let keeper = Keeper::default();
    let epoch = keeper.epoch();
    let err = keeper.ask_then(stand_in(ANSWERS), &look(), SOON, epoch, || keeper.forget()).unwrap_err();
    assert!(err.contains("nothing was read"), "{err}");
    assert!(held(&keeper.kept).is_none(), "the reader that held what it saw was ended");
    assert!(held(&keeper.child).is_none());
}

#[test]
fn what_the_reader_said_before_it_stopped_is_in_the_error() {
    let keeper = Keeper::default();
    let err = ask(&keeper, stand_in("echo 'yantrik-ocr: cannot load the OCR model /opt/yantrik/share/ocr/x.rten: boom' >&2; exit 1"), SOON).unwrap_err();
    assert!(err.contains("boom"), "{err}");
    assert!(err.contains("/opt/yantrik/share/ocr/x.rten"), "{err}");
}

#[test]
fn a_line_it_said_is_kept_to_a_bound_in_the_error() {
    let keeper = Keeper::default();
    let err = ask(&keeper, stand_in("head -c 200000 /dev/zero | tr '\\0' x >&2; echo >&2; exit 1"), SOON).unwrap_err();
    assert!(err.contains("xxx") && err.len() < 600, "{} bytes", err.len());
}

#[test]
fn the_address_space_ceiling_is_set_in_the_reader() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("yantrik-reader-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let bin = dir.join("yantrik-ocr");
    std::fs::write(&bin, "#!/bin/sh\nulimit -v\n").expect("a stand-in");
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let out = serving(&bin).output().expect("it runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), (READER_MEMORY / 1024).to_string());
}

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

/// The lock, or Private mode, comes after the reader started and before its request is sent.
#[test]
fn a_forget_after_the_reader_started_ends_it_before_it_is_asked() {
    let keeper = Keeper::default();
    let epoch = keeper.epoch();
    let asked = std::cell::Cell::new(false);
    let command = || {
        keeper.forget();
        stand_in(ANSWERS)()
    };
    let err = keeper.ask_then(command, &look(), SOON, epoch, || asked.set(true)).unwrap_err();
    assert!(err.contains("nothing was read"), "{err}");
    assert!(!asked.get(), "the reader was not even asked what was on screen");
    assert!(held(&keeper.kept).is_none() && held(&keeper.child).is_none(), "no reader was left");
}

/// What a reader says on its output is read whole and bounded.
#[test]
fn an_answer_line_longer_than_the_bound_is_dropped_and_the_answer_after_it_is_taken() {
    let keeper = Keeper::default();
    let junk = concat!("while read line; do ", take_id!(), r#" head -c 5000000 /dev/zero | tr '\0' x; echo; echo "{\"id\": $id, \"lines\": [], \"pid\": $$}"; done"#);
    let answer = ask(&keeper, stand_in(junk), SOON).expect("the answer after the long line");
    assert_eq!(answer["lines"], serde_json::json!([]));
    keeper.forget();
}

#[test]
fn a_line_past_the_bound_never_reaches_a_read() {
    let (tx, rx) = waiting();
    let long = "x".repeat(MOST_ANSWER + 1);
    forward(std::io::Cursor::new(format!("{long}\nafter\n")), &tx);
    drop(tx);
    assert_eq!(rx.iter().collect::<Vec<_>>(), ["after"]);
}

/// A reader that talks without being asked cannot grow the shell: a few lines wait, and the
/// rest wait in the reader's own pipe until a read takes them.
#[test]
fn what_nobody_takes_is_not_held_beyond_a_few_lines() {
    assert!(WAITING_LINES <= 16, "a few lines, not a queue");
    let (tx, rx) = waiting();
    let talking = std::thread::spawn(move || forward(std::io::Cursor::new("stray\n".repeat(1_000)), &tx));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!talking.is_finished(), "the rest is not taken in while nobody takes what is waiting");
    // `take`, not a full drain: each line taken frees a slot the waiting forwarder refills at once,
    // so counting to empty races it. That the rest waits is shown by `is_finished` above.
    assert_eq!(rx.try_iter().take(WAITING_LINES).count(), WAITING_LINES);
    // Taking them lets the rest through, and every one arrives.
    let rest = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(2)).ok()).count();
    assert_eq!(rest, 1_000 - WAITING_LINES);
    assert!(talking.join().is_ok());
}

/// The bound itself, without a forwarder to race: exactly `WAITING_LINES` fit, not one more.
#[test]
fn exactly_a_few_lines_wait() {
    let (tx, _rx) = waiting();
    let held = std::iter::repeat_with(|| tx.try_send(String::new())).take_while(Result::is_ok).take(WAITING_LINES + 1).count();
    assert_eq!(held, WAITING_LINES);
}

/// A reader that will not die (stuck in the kernel) must not hold up `forget`, which takes the
/// same lock to signal it.
#[test]
fn ending_a_reader_that_will_not_die_neither_blocks_forget_nor_waits_for_ever() {
    let started = start(stand_in("exec sleep 60")()).expect("a reader");
    let child = Arc::clone(&started.child);
    let ending = std::thread::spawn(move || {
        let began = Instant::now();
        // The signal is lost: the reader is as good as stuck.
        end_with(started, |_| {});
        began.elapsed()
    });
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    let _ = held(&child).kill();
    assert!(asked.elapsed() < Duration::from_millis(100), "forget waited for the end to finish");
    assert!(ending.join().is_ok());

    // And with nothing to stop the wait but its own bound: it ends, and the reader is left to
    // whoever collects it.
    let started = start(stand_in("exec sleep 60")()).expect("a reader");
    let child = Arc::clone(&started.child);
    let began = Instant::now();
    end_with(started, |_| {});
    assert!(began.elapsed() < COLLECT_PAUSE * COLLECT_POLLS * 3, "the wait is bounded");
    let _ = held(&child).kill();
    let _ = held(&child).wait();
}

/// A reader reused for this read, that stops long after the request came, crashed on it: it
/// is not asked the same again.
#[test]
fn a_reader_that_stops_long_after_the_request_is_not_tried_again() {
    let keeper = Keeper::default();
    let one_then_late = concat!("read line; ", take_id!(), r#" echo "{\"id\": $id, \"lines\": [], \"pid\": $$}"; read line; sleep 1.5; exit 0"#);
    ask(&keeper, stand_in(one_then_late), SOON).expect("an answer");
    let err = ask(&keeper, || unreachable!("a read that crashed its reader is not retried"), SOON).unwrap_err();
    assert!(err.contains("stopped before it answered"), "{err}");
    assert!(held(&keeper.kept).is_none());
}
