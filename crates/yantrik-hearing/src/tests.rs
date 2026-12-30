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
fn failed_spawn_never_waits_for_readiness() {
    let cmd = Command::new("/dev/null/not-a-worker");
    assert_eq!(
        Worker::spawn(cmd, || true, STARTUP).err(),
        Some(Error::Unavailable)
    );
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
    assert!(w.is_stopped());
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
fn worker_outlives_the_starting_thread_and_answers_after_silence() {
    use std::os::unix::process::CommandExt;
    let mut w = std::thread::spawn(|| {
        let mut cmd = fixture(
            r"printf YH01
            /bin/dd bs=1 count=16 >/dev/null; printf '\001\0\0\0\0\0\0\0\0\0\0\0'
            /bin/dd bs=1 count=16 >/dev/null; printf '\002\0\0\0\0\0\0\0\002\0\0\0ok'",
        );
        // SAFETY: one Linux syscall, no allocation between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Worker::spawn(cmd, || true, STARTUP).unwrap()
    })
    .join()
    .unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(w.transcribe(&[0.0], || true).unwrap(), "");
    assert_eq!(w.transcribe(&[0.5], || true).unwrap(), "ok");
}

#[test]
fn reject_bad_audio_before_sending() {
    let mut w =
        worker(r"/bin/dd bs=1 count=16 >/dev/null; printf '\001\0\0\0\0\0\0\0\002\0\0\0ok'");
    for pcm in [
        &[][..],
        &[f32::INFINITY],
        &[f32::NAN],
        &vec![0.; MAX_SAMPLES + 1],
    ] {
        assert_eq!(w.transcribe(pcm, || true), Err(Error::Invalid));
    }
    assert_eq!(w.transcribe(&[0.5], || false), Err(Error::Cancelled));
    assert!(!w.is_stopped());
    // Cancel between preflight and the first write.
    let checked = std::cell::Cell::new(false);
    assert_eq!(
        w.transcribe(&[0.5], || !checked.replace(true)),
        Err(Error::Cancelled)
    );
    assert_eq!(
        w.request(&[0.5], || true, Duration::ZERO),
        Err(Error::Timeout)
    );
    assert_eq!(w.transcribe(&[0.5], || true).unwrap(), "ok");
}

#[test]
fn reject_invalid_or_oversized_text() {
    for bytes in [
        r"\377\377\377\377",
        r"\001\0\0\0\377",
        r"\002\0\0\0a\n",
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
fn sealed_native_recognizes_speech_after_silence() {
    let root = std::path::PathBuf::from(std::env::var_os("HEARING_FIXTURE").unwrap());
    let runtime = root.join("runtime");
    let models = root.join("parakeet");
    let mut w = std::thread::spawn(move || Worker::sealed(&runtime, &models, || true))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(w.transcribe(&vec![0.0; 32_000], || true).unwrap(), "");
    // Existing synthetic fixture, mono PCM16 at 16 kHz.
    let wave = std::fs::read(root.join("open-notes.wav")).unwrap();
    let start = wave.windows(4).position(|b| b == b"data").unwrap() + 8;
    let samples = wave[start..]
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect::<Vec<_>>();
    let text = w.transcribe(&samples, || true).unwrap();
    assert!(text.to_ascii_lowercase().contains("open the notes"));

    let mut full: Vec<_> = samples.iter().copied().cycle().take(MAX_SAMPLES).collect();
    assert_eq!(full.len(), MAX_SAMPLES);
    for noisy in [false, true] {
        if noisy {
            // Deterministic uniform noise, scaled to 10 dB signal-to-noise.
            let power = full.iter().map(|x| x * x).sum::<f32>() / full.len() as f32;
            let amplitude = (3.0 * power / 10.0).sqrt();
            let mut seed = 1786u32;
            for x in &mut full {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed as i32) as f32 / i32::MAX as f32;
                *x = (*x + amplitude * noise).clamp(-1.0, 1.0);
            }
        }
        let start = Instant::now();
        let text = w.transcribe(&full, || true).unwrap();
        eprintln!("30 s, noisy={noisy}, exchange {:?}", start.elapsed());
        assert!(text.to_ascii_lowercase().contains("open the notes"));
    }
}
