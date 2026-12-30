use super::client::*;
use super::*;
use std::process::Command;
use std::time::{Duration, Instant};

fn fixture(body: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", body]);
    cmd
}

fn worker(body: &str) -> Worker {
    Worker::spawn(fixture(&format!("printf YS01; {body}")), || true, STARTUP).unwrap()
}

/// Reads the header (12 bytes) and the 5 bytes "Hello" of one request, then answers for turn 1 with 4 bytes of sound.
const ANSWER_ONCE: &str = r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\004\0\0\0\001\002\003\004'";

#[test]
fn the_sound_that_comes_back_is_the_sound_of_this_turn() {
    let mut w = worker(ANSWER_ONCE);
    assert_eq!(w.speak("Hello", || true).unwrap(), [1, 2, 3, 4]);
    assert!(w.is_alive());
}

#[test]
fn a_sentence_the_worker_says_it_cannot_make_costs_that_sentence_only() {
    // Turn 1: one byte of answer (the word for "cannot"); turn 2: 4 bytes of sound.
    let mut w = worker(r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\001\0\0\0\0'; /bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\002\0\0\0\0\0\0\0\004\0\0\0\001\002\003\004'");
    assert_eq!(w.speak("Hello", || true), Err(Error::Cannot));
    assert!(w.is_alive(), "the worker is well");
    assert_eq!(w.speak("Hello", || true).unwrap(), [1, 2, 3, 4]);
}

#[test]
fn a_worker_that_is_slow_to_start_is_given_up_at_its_deadline_and_a_stop_during_start_is_heard() {
    let start = Instant::now();
    assert_eq!(Worker::spawn(fixture("exec /bin/sleep 30"), || true, Duration::from_millis(100)).err(), Some(Error::Timeout));
    assert!(start.elapsed() < Duration::from_secs(5));
    let start = Instant::now();
    assert_eq!(
        Worker::spawn(fixture("exec /bin/sleep 30"), || start.elapsed() < Duration::from_millis(80), STARTUP).err(),
        Some(Error::Cancelled)
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(Worker::spawn(fixture("exec /bin/sleep 30"), || false, STARTUP).err(), Some(Error::Cancelled));
}

#[test]
fn a_wrong_greeting_or_no_greeting_is_refused() {
    assert_eq!(Worker::spawn(fixture("printf YH01"), || true, STARTUP).err(), Some(Error::Invalid));
    assert_eq!(Worker::spawn(fixture("exit 1"), || true, STARTUP).err(), Some(Error::Stopped));
    assert_eq!(Worker::spawn(Command::new("/dev/null/not-a-worker"), || true, STARTUP).err(), Some(Error::Unavailable));
}

#[test]
fn a_worker_that_dies_in_the_middle_is_retired_for_good() {
    let mut w = worker(r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\010\0\0\0\001\002'");
    assert_eq!(w.speak("Hello", || true), Err(Error::Stopped));
    assert!(!w.is_alive());
    assert_eq!(w.speak("Hello", || true), Err(Error::Stopped));
}

#[test]
fn an_answer_for_the_wrong_turn_is_refused_and_the_worker_retired() {
    let mut w = worker(r"for i in 1 2; do /bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\002\0\0\0\001\002'; done");
    assert_eq!(w.speak("Hello", || true).unwrap(), [1, 2]);
    assert_eq!(w.speak("Hello", || true), Err(Error::Stale));
    assert!(!w.is_alive());
}

#[test]
fn too_much_sound_or_half_a_sample_is_refused() {
    let too_much = format!(r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\\{:03o}\\{:03o}\\{:03o}\0'", (MAX_SOUND + 2) & 255, ((MAX_SOUND + 2) >> 8) & 255, ((MAX_SOUND + 2) >> 16) & 255);
    for body in [too_much.as_str(), r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\003\0\0\0\001\002\003'", r"/bin/dd bs=1 count=17 >/dev/null 2>&1; printf '\001\0\0\0\0\0\0\0\001\0\0\0\005'"] {
        let mut w = worker(body);
        assert_eq!(w.speak("Hello", || true), Err(Error::Invalid), "{body}");
        assert!(!w.is_alive());
    }
}

#[test]
fn a_text_that_may_not_be_asked_is_refused_before_a_byte_is_sent_and_the_worker_lives() {
    let mut w = worker(ANSWER_ONCE);
    for bad in ["", "a\nb", "a\u{0}b", "a\u{85}b", &"x".repeat(MAX_TEXT + 1)] {
        assert_eq!(w.speak(bad, || true), Err(Error::Invalid));
    }
    assert!(askable(&"x".repeat(MAX_TEXT)) && !askable(&"é".repeat(MAX_TEXT)));
    assert!(w.is_alive());
    assert_eq!(w.speak("Hello", || true).unwrap(), [1, 2, 3, 4]);
}

#[test]
fn a_stop_at_each_moment_ends_the_turn_and_a_stop_before_the_first_byte_keeps_the_worker() {
    // Before anything is sent.
    let mut w = worker(ANSWER_ONCE);
    assert_eq!(w.speak("Hello", || false), Err(Error::Cancelled));
    assert!(w.is_alive());
    // Between the last check and the first write.
    let asked = std::cell::Cell::new(0);
    assert_eq!(w.speak("Hello", || { asked.set(asked.get() + 1); asked.get() < 2 }), Err(Error::Cancelled));
    assert!(w.is_alive());
    // While the worker makes the sentence: the worker is retired (its answer would come for a turn nobody waits for).
    let mut w = worker("exec /bin/sleep 30");
    let start = Instant::now();
    assert_eq!(w.speak("Hello", || start.elapsed() < Duration::from_millis(80)), Err(Error::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!w.is_alive());
}

#[test]
fn a_sentence_that_passes_its_deadline_retires_the_worker() {
    let mut w = worker("exec /bin/sleep 30");
    let start = Instant::now();
    assert_eq!(w.request("Hello", || true, Duration::from_millis(150)), Err(Error::Timeout));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!w.is_alive());
}

#[test]
fn the_deadline_is_five_seconds_and_three_times_the_sound_that_is_expected() {
    let short = deadline_for("Hi.");
    assert!(short >= Duration::from_secs(5) && short < Duration::from_secs(7), "{short:?}");
    let longer = deadline_for(&"word ".repeat(40));
    assert!(longer > short + Duration::from_secs(10), "{longer:?}");
    // The most: 5 s and three times the longest sound that may come back (40 s).
    assert_eq!(deadline_for(&"x".repeat(MAX_TEXT)), Duration::from_secs(5 + 3 * 40));
}

#[test]
fn the_sealed_command_mounts_only_the_runtime_and_the_model_read_only_and_keeps_the_denials() {
    let cmd = Worker::sealed_command("/usr/bin/bwrap", std::path::Path::new("/opt/yantrik/lib/hearing"), std::path::Path::new("/opt/yantrik/models/kokoro"), 99).unwrap();
    let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    let has = |seq: &[&str]| args.windows(seq.len()).any(|w| w == seq);
    assert!(has(&["--ro-bind", "/opt/yantrik/lib/hearing", "/hearing"]), "{args:?}");
    assert!(has(&["--ro-bind", "/opt/yantrik/models/kokoro", "/model"]), "{args:?}");
    for denial in ["--unshare-all", "--die-with-parent", "--clearenv", "--disable-userns"] {
        assert!(args.iter().any(|a| a == denial), "{denial} missing");
    }
    for banned in ["--bind", "--bind-try", "--dev-bind", "--share-net", "--unshare-all-try"] {
        assert!(!args.iter().any(|a| a == banned), "{banned} is not allowed");
    }
    // Every mount that is not the system's is read-only, and none is the person's home.
    assert!(!args.iter().any(|a| a.starts_with("/home") || a.starts_with("/root")));
    assert_eq!(args.last().map(String::as_str), Some("/usr/lib/yantrik/yantrik-speaking"));
}

#[test]
#[ignore = "needs the built worker in $SPEAKING_FIXTURE/usr-lib (installed as /usr/lib/yantrik/yantrik-speaking), libonnxruntime.so in runtime/, model_uint8.onnx and voices/af_heart.bin in kokoro/, espeak-ng and bubblewrap"]
fn sealed_native_says_a_sentence_and_the_next_while_the_first_plays() {
    use std::os::fd::AsRawFd;
    let root = std::path::PathBuf::from(std::env::var_os("SPEAKING_FIXTURE").unwrap());
    let (runtime, models) = (root.join("runtime"), root.join("kokoro"));
    let program = std::env::var("SPEAKING_PROGRAM").unwrap();
    let filter = yantrik_sandbox::seccomp::as_pipe().unwrap();
    let command = Worker::sealed_command("/usr/bin/bwrap", &runtime, &models, filter.as_raw_fd()).unwrap();
    // The program under test is mounted where the image installs it.
    let mut args: Vec<_> = command.get_args().map(|a| a.to_owned()).collect();
    let end = args.len() - 1;
    args.splice(end..end, ["--ro-bind".into(), program.into(), "/usr/lib/yantrik/yantrik-speaking".into()]);
    let mut sealed = Command::new(command.get_program());
    sealed.args(args);
    yantrik_sandbox::sealing_descriptors(&mut sealed, filter.as_raw_fd());
    let began = Instant::now();
    let mut w = Worker::spawn(sealed, || true, STARTUP).unwrap();
    eprintln!("loaded in {:?}", began.elapsed());
    for text in ["Hello there, how are you today?", "The quick brown fox jumps over the lazy dog, and then it sits down to rest for a while.", "Opening the notes app."] {
        let began = Instant::now();
        let pcm = w.speak(text, || true).unwrap();
        eprintln!("{} bytes ({:.1} s of sound) in {:?}", pcm.len(), pcm.len() as f32 / (2.0 * RATE as f32), began.elapsed());
        assert!(pcm.len() > RATE as usize / 2, "less than a quarter second of sound for a sentence");
        let loud = pcm.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
        assert!(loud > 1000, "silence");
    }
}

#[test]
fn the_first_sentence_has_a_limit_of_three_seconds_and_once_its_length_and_the_others_keep_theirs() {
    // "It is nine." is 11 characters: 785 ms of sound is expected (14 characters to the second).
    assert_eq!(first_deadline_for("It is nine."), Duration::from_secs(3) + Duration::from_millis(785));
    assert_eq!(deadline_for("It is nine."), Duration::from_secs(5) + Duration::from_millis(3 * 785));
    let long = "x".repeat(1000);
    assert_eq!(first_deadline_for(&long), Duration::from_secs(3) + Duration::from_secs(40), "at most the longest sound that may come");
    assert!(first_deadline_for("Hello") < deadline_for("Hello"));
}

#[test]
fn a_first_sentence_that_hangs_is_given_up_at_its_own_limit_and_the_worker_is_retired() {
    let mut w = worker("exec /bin/sleep 30");
    let began = Instant::now();
    assert_eq!(w.request("Hello", || true, Duration::from_millis(100)), Err(Error::Timeout));
    assert!(began.elapsed() < Duration::from_secs(3));
    assert!(!w.is_alive());
}
