use super::*;

fn shutdown() {
    let until = Instant::now() + Duration::from_secs(1);
    begin_shutdown();
    wait_until(until);
}

#[test]
fn failure_holds_off_a_broken_worker_for_ten_minutes() {
    let now = Instant::now();
    let mut retry = Backoff::default();
    assert!(retry.ready(now));
    retry.failed(now);
    assert!(!retry.ready(now + Duration::from_secs(599)));
    assert!(retry.ready(now + Duration::from_secs(600)));
}

#[test]
fn new_chat_discards_late_words_after_the_busy_check() {
    let src = include_str!("../../wire/chat.rs");
    let handler = src.split_once("ui.on_lens_new_chat(").unwrap().1;
    let busy = handler.find("if let Some((mind, task)) = busy").unwrap();
    let cancel = handler.find("crate::voice::cancel(&ui)").unwrap();
    assert!(busy < cancel && handler[busy..cancel].contains("return;"));
    assert!(cancel < handler.find("streaming::clear(model)").unwrap());
}

#[test]
fn supported_desktop_languages_can_use_parakeet() {
    for lang in ["en", "fr", "es", "de", "pt"] {
        assert!(supported(lang));
    }
    for lang in ["", "hi", "ar", "zh", "ja", "ko", "english"] {
        assert!(!supported(lang));
    }
}

#[test]
fn invalid_ticket_sends_no_samples() {
    let (_, ready) = sync_channel(1);
    let (send, samples) = sync_channel(1);
    let (_, answer) = sync_channel(1);
    let turn = Turn {
        _live: Arc::new(()),
        ready,
        send,
        answer,
    };
    let stale = Ticket(u64::MAX);
    assert!(matches!(
        turn.finish(vec![0.2], stale, &slint::Weak::default()),
        Err(CANCELLED)
    ));
    assert!(matches!(
        samples.try_recv(),
        Err(TryRecvError::Disconnected)
    ));
}

#[test]
fn incomplete_turn_never_reaches_either_model() {
    for pcm in [vec![], vec![0.0; 480_001], vec![0.1, f32::NAN, 0.1]] {
        let (_, ready) = sync_channel(1);
        let (send, samples) = sync_channel(1);
        let (_, answer) = sync_channel(1);
        let turn = Turn {
            _live: Arc::new(()),
            ready,
            send,
            answer,
        };
        assert!(matches!(
            turn.finish(pcm, Ticket::current(), &slint::Weak::default()),
            Err(INCOMPLETE)
        ));
        assert!(matches!(
            samples.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }
}

#[test]
fn dropped_capture_cannot_load_or_send() {
    let (ready, _) = sync_channel(1);
    let (reply, _) = sync_channel(1);
    let (_, samples) = sync_channel(1);
    let job = Job {
        live: Weak::new(),
        ticket: Ticket::current(),
        parakeet: true,
        fallback: "/dev/null/whisper".into(),
        ui: slint::Weak::default(),
        ready,
        samples,
        reply,
    };
    let mut model = None;
    let mut count = 0;
    assert!(matches!(
        job.run(&mut model, &mut count, &mut Backoff::default()),
        Err(CANCELLED)
    ));
    assert!(model.is_none());
    assert_eq!(count, 0);
}

#[test]
fn no_local_weights_offers_typing() {
    assert!(matches!(
        smaller(Path::new("/dev/null/whisper")),
        Err(MODEL_MISSING)
    ));
}

#[test]
#[ignore = "requires pinned base in YANTRIK_TEST_WHISPER_BASE, run alone"]
fn a_complete_turn_waits_for_local_base_and_retains_its_scores() {
    let ui = slint::Weak::default();
    let dir = std::env::var("YANTRIK_TEST_WHISPER_BASE").unwrap();
    // A pressure notification prevents fallback even when /proc has room.
    let low = yantrik_os::SystemSnapshot {
        memory_total_bytes: 8 << 30,
        memory_used_bytes: 8 << 30,
        ..Default::default()
    };
    super::super::on_snapshot(&low, false);
    let refused = matches!(smaller(Path::new(&dir)), Err(MODEL_MISSING));
    super::super::on_snapshot(&Default::default(), false);
    assert!(refused);
    let config = VoiceConfig {
        whisper_model_dir: Some(dir),
        ..Default::default()
    };
    let pcm = include_bytes!("../open-notes.wav")[44..]
        .chunks_exact(2)
        .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0)
        .collect::<Vec<_>>();
    let ticket = Ticket::current();
    // Force the local fallback through the same owner and channel as a press.
    let turn = begin(ticket, "ja", &config, &ui).unwrap();
    let (words, confidence) = turn.finish(pcm, ticket, &ui).unwrap();
    assert!(words.to_lowercase().contains("open the notes"));
    assert!(confidence.is_some());
    shutdown();
    assert!(DONE.load(Ordering::Acquire));
}

#[test]
#[ignore = "run alone in a private mount namespace with a broken worker and local base"]
fn failed_start_keeps_the_ready_fallback_for_the_next_press() {
    assert!(Room::read().start_large());
    assert!(Path::new("/opt/yantrik/lib/hearing/yantrik-hearing").is_file());
    assert!(Path::new("/opt/yantrik/models/parakeet/encoder.int8.onnx").is_file());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("weights");
    std::os::unix::fs::symlink(std::env::var("YANTRIK_TEST_WHISPER_BASE").unwrap(), &path).unwrap();
    let config = VoiceConfig {
        whisper_model_dir: Some(path.to_str().unwrap().to_owned()),
        ..Default::default()
    };
    let ui = slint::Weak::default();
    let ticket = Ticket::current();
    let press = || begin(ticket, "en", &config, &ui).unwrap();
    let first = press();
    first.ready.recv_timeout(Duration::from_secs(30)).unwrap();
    // Remove only our temporary link. Reloading the fallback would now fail.
    std::fs::remove_file(path).unwrap();
    drop(first);
    let pcm = include_bytes!("../open-notes.wav")[44..]
        .chunks_exact(2)
        .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0)
        .collect();
    let (words, confidence) = press().finish(pcm, ticket, &ui).unwrap();
    assert!(words.to_lowercase().contains("open the notes") && confidence.is_some());
    shutdown();
    assert!(DONE.load(Ordering::Acquire));
}

#[test]
#[ignore = "requires installed sealed hearing worker and Parakeet weights, run alone"]
fn sealed_turn_after_silence_uses_no_whisper_confidence() {
    let ui = slint::Weak::default();
    let config = VoiceConfig {
        whisper_model_dir: Some("/dev/null/no-fallback".into()),
        ..Default::default()
    };
    let ticket = Ticket::current();
    let press = || begin(ticket, "en", &config, &ui).unwrap();
    let (words, confidence) = press().finish(vec![0.0; 32_000], ticket, &ui).unwrap();
    assert!(words.is_empty() && confidence.is_none());
    // Abort the next press after readiness, before it supplied any samples.
    let aborted = press();
    aborted.ready.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(aborted);
    let pcm = include_bytes!("../open-notes.wav")[44..]
        .chunks_exact(2)
        .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0)
        .collect();
    let (words, confidence) = press().finish(pcm, ticket, &ui).unwrap();
    assert!(words.to_lowercase().contains("open the notes"));
    assert!(confidence.is_none());
    shutdown();
    assert!(DONE.load(Ordering::Acquire));
}
