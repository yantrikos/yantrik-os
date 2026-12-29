use super::*;

fn fixture(body: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", body]);
    cmd
}

fn worker(body: &str) -> Worker {
    Worker::spawn(fixture(&format!("printf YH01; {body}")), || true, STARTUP).unwrap()
}

#[test]
fn refuses_missing_or_wrong_greeting() {
    for (script, expected) in [("exit 1", Error::Stopped), ("printf YH02", Error::Invalid)] {
        assert_eq!(
            Worker::spawn(fixture(script), || true, STARTUP).err(),
            Some(expected)
        );
    }
}

#[test]
fn cancelled_start_never_waits_for_a_model() {
    assert_eq!(
        Worker::spawn(fixture("exec /bin/sleep 30"), || false, STARTUP).err(),
        Some(Error::Cancelled)
    );
}

#[test]
fn startup_has_a_deadline() {
    assert_eq!(
        Worker::spawn(
            fixture("exec /bin/sleep 30"),
            || true,
            Duration::from_millis(100)
        )
        .err(),
        Some(Error::Timeout)
    );
}

#[test]
fn crash_is_terminal() {
    let mut w = worker("exit 1");
    assert_eq!(w.transcribe(&[0.5], || true), Err(Error::Stopped));
    assert!(w.child.is_none());
}

#[test]
fn blocked_write_and_blocked_read_both_time_out() {
    for n in [MAX_SAMPLES, 1] {
        let mut w = worker("exec /bin/sleep 30");
        let start = Instant::now();
        assert_eq!(
            w.request(&vec![0.0; n], || true, Duration::from_millis(200)),
            Err(Error::Timeout)
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(w.child.is_none());
    }
}

#[test]
fn disarming_while_waiting_reaps_the_worker() {
    let mut w = worker("exec /bin/sleep 30");
    let start = Instant::now();
    assert_eq!(
        w.transcribe(&[0.0], || start.elapsed() < Duration::from_millis(60)),
        Err(Error::Cancelled)
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(w.child.is_none());
}

#[test]
fn only_the_current_turn_may_answer() {
    // Read one 12-byte header and one sample each time. Reply twice with turn 1.
    let mut w = worker(
        r"for i in 1 2; do /bin/dd bs=1 count=16 >/dev/null; printf '\001\0\0\0\0\0\0\0\002\0\0\0ok'; done",
    );
    assert_eq!(w.transcribe(&[0.5], || true).unwrap(), "ok");
    assert_eq!(w.transcribe(&[0.5], || true), Err(Error::Stale));
    assert_eq!(w.transcribe(&[0.5], || true), Err(Error::Stopped));
}

#[test]
fn reject_bad_audio_before_sending() {
    for pcm in [
        &[][..],
        &[f32::INFINITY],
        &[f32::NAN],
        &vec![0.; MAX_SAMPLES + 1],
    ] {
        let mut w = worker("exec /bin/sleep 30");
        assert_eq!(w.transcribe(pcm, || true), Err(Error::Invalid));
        assert!(w.child.is_none());
    }
}

#[test]
fn reject_invalid_or_oversized_text() {
    for bytes in [
        r"\377\377\377\377",
        r"\001\0\0\0\377",
        r"\001\0\0\0\n",
        r"\002\0\0\0  ",
        r"\003\0\0\0\342\200\256", // right-to-left override
        r"\003\0\0\0\342\200\213", // zero-width space
    ] {
        let mut w = worker(&format!(
            r"/bin/dd bs=1 count=16 >/dev/null; printf '\001\0\0\0\0\0\0\0{bytes}'"
        ));
        assert_eq!(w.transcribe(&[0.1], || true), Err(Error::Invalid));
    }
}

#[test]
fn cancels_during_load_and_refuses_a_cut_off_answer() {
    let start = Instant::now();
    let result = Worker::spawn(
        fixture("exec /bin/sleep 30"),
        || start.elapsed() < Duration::from_millis(80),
        STARTUP,
    );
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert!(start.elapsed() < Duration::from_secs(5));

    let mut w =
        worker(r"/bin/dd bs=1 count=16 >/dev/null; printf '\001\0\0\0\0\0\0\0\010\0\0\0part'");
    assert_eq!(w.transcribe(&[0.1], || true), Err(Error::Stopped));
    assert!(w.child.is_none());
}

#[test]
#[ignore = "needs the staged native worker, verified model files and bubblewrap"]
fn sealed_native_recognizes_synthetic_fixture_twice() {
    let root = std::path::PathBuf::from(std::env::var_os("HEARING_FIXTURE").unwrap());
    let mut w = Worker::sealed(&root.join("runtime"), &root.join("parakeet"), || true).unwrap();
    // Existing synthetic fixture, mono PCM16 at 16 kHz.
    let wave = std::fs::read(root.join("open-notes.wav")).unwrap();
    let start = wave.windows(4).position(|b| b == b"data").unwrap() + 8;
    let samples = wave[start..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect::<Vec<_>>();
    for _ in 0..2 {
        let text = w.transcribe(&samples, || true).unwrap();
        assert!(
            text.to_ascii_lowercase().contains("open the notes"),
            "{text}"
        );
    }
}
