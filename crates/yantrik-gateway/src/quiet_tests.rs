use super::*;
use std::sync::mpsc;

fn delta(s: &str) -> String {
    format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{"content":s}}]}))
}

#[test]
fn keep_alives_and_empty_chunks_are_not_an_answer() {
    let mut scan = Scan::default();
    assert!(!scan.feed(b": keep-alive\n\n"));
    assert!(!scan.feed(b"data:\n\n"));
    assert!(!scan.feed(b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n"));
    assert!(!scan.feed(b"data: {}\n\n"));
    assert!(!scan.feed(b"event: ping\n\n"));
    // A line split across reads is one line.
    assert!(!scan.feed(b"data: {\"choices\":[{\"delta\":{\"con"));
    assert!(scan.feed(b"tent\":\"1\"}}]}\n\n"));
    assert!(scan.feed(delta("2").as_bytes()));
    assert!(!scan.finished && !scan.tools);
    assert!(scan.feed(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"hm\"}}]}\n\n"), "thinking is bytes");
    assert!(scan.feed(b"data: [DONE]\n\n") && scan.finished);
}

#[test]
fn a_usage_event_is_the_end_only_after_an_answer_and_with_nothing_after_it() {
    let usage = b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1}}\n\n";
    let mut scan = Scan::default();
    assert!(scan.feed(usage) && !scan.finished, "nothing was answered yet");
    scan.feed(delta("1").as_bytes());
    assert!(!scan.finished, "text after a usage event, then a cut");
    scan.feed(usage);
    assert!(scan.finished, "text, then usage: complete");
    scan.feed(delta("2").as_bytes());
    assert!(!scan.finished, "more text takes it back");
    scan.feed(b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n");
    scan.feed(usage);
    scan.feed(delta("3").as_bytes());
    assert!(scan.finished, "a finish reason is never taken back");
}

#[test]
fn only_a_finish_reason_that_says_something_is_a_finish() {
    for reason in ["false", "true", "0", "\"\"", "null", "{}"] {
        let mut scan = Scan::default();
        scan.feed(delta("1").as_bytes());
        scan.feed(format!("data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":{reason}}}]}}\n\n").as_bytes());
        assert!(!scan.finished, "{reason}");
    }
}

#[test]
fn text_in_parts_and_in_a_long_event_was_shown() {
    let mut scan = Scan::default();
    assert!(scan.feed(b"data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"thinking\",\"thinking\":[]}]}}]}\n\n"));
    assert!(!scan.shown, "a thinking part is nothing shown");
    scan.feed(b"data: {\"choices\":[{\"delta\":{\"content\":[{\"type\":\"text\",\"text\":\"1\"}]}}]}\n\n");
    assert!(scan.shown);
    let mut scan = Scan::default();
    scan.feed(delta(&"a".repeat(200 * 1024)).as_bytes());
    assert!(scan.shown, "an event over 64 KB");
}

#[test]
fn a_tool_call_is_remembered() {
    let mut scan = Scan::default();
    assert!(scan.feed(b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\n"));
    assert!(scan.tools);
}

struct Spy {
    lines: Mutex<Vec<(Instant, bool, Arc<Pressed>)>>,
    cleared: Arc<AtomicU64>,
    /// The desk declines the line.
    none: bool,
    asked: AtomicU64,
}

struct Guard(Arc<AtomicU64>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl crate::Accounts for Spy {
    fn models(&self) -> Vec<crate::ModelInfo> { Vec::new() }
    fn target(&self, _: &str, _: &str) -> Result<crate::Target, crate::Refusal> { unreachable!() }
    fn private_mode(&self) -> bool { false }
    fn quiet_line(&self, q: QuietCall) -> Option<Box<dyn Send>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.none {
            return None;
        }
        self.lines.lock().unwrap().push((q.since, q.can_retry, q.press));
        Some(Box::new(Guard(self.cleared.clone())))
    }
}

/// A provider that writes what it is told and stops, errors or ends when it is told.
struct Pipe(mpsc::Receiver<Option<Vec<u8>>>);
impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.recv() {
            Ok(Some(b)) => {
                buf[..b.len()].copy_from_slice(&b);
                Ok(b.len())
            }
            Ok(None) => Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset")),
            Err(_) => Ok(0),
        }
    }
}

fn watch(first_ms: u64, between_ms: u64, after_text: bool) -> (Watched, Arc<Note>, mpsc::Sender<Option<Vec<u8>>>, Arc<Spy>) {
    let (tx, rx) = mpsc::channel();
    let spy = Arc::new(Spy { lines: Mutex::new(Vec::new()), cleared: Arc::new(AtomicU64::new(0)), none: false, asked: AtomicU64::new(0) });
    let cfg = Quiet {
        patience: Patience { first: Duration::from_millis(first_ms), between: Duration::from_millis(between_ms) },
        accounts: spy.clone(),
        cancel: Arc::new(|| {}),
        on_cut: Arc::new(|_, _| {}),
        connected: Arc::new(|| true),
        end_upstream: Arc::new(|| {}),
        cancelled: Arc::new(|| false),
    };
    let (w, note) = Watched::new(Box::new(Pipe(rx)), cfg);
    (w, note, tx, spy)
}

fn read_some(w: &mut Watched) -> String {
    let mut buf = [0u8; 4096];
    let n = w.read(&mut buf).unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn rest(w: &mut Watched) -> String {
    let mut text = String::new();
    w.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn a_connection_reset_ends_with_one_error_event_and_a_clean_end() {
    let (mut w, note, tx, _) = watch(5_000, 5_000, true);
    tx.send(Some(delta("1 2").into_bytes())).unwrap();
    assert!(read_some(&mut w).contains("1 2"));
    tx.send(None).unwrap();
    let tail = rest(&mut w);
    assert_eq!(tail, CUT_EVENT);
    assert_eq!(note.end(), Some(End::ProviderCut));
    assert_eq!(End::ProviderCut.outcome(), "upstream_cut_off");
}

#[test]
fn a_clean_close_before_the_end_is_a_cut_and_a_finished_stream_is_not() {
    let (mut w, note, tx, _) = watch(5_000, 5_000, true);
    tx.send(Some(delta("1").into_bytes())).unwrap();
    drop(tx);
    let all = rest(&mut w);
    assert!(all.ends_with(CUT_EVENT), "{all}");
    assert_eq!(note.end(), Some(End::ProviderCut));

    let (mut w, note, tx, _) = watch(5_000, 5_000, true);
    tx.send(Some(format!("{}data: [DONE]\n\n", delta("1")).into_bytes())).unwrap();
    drop(tx);
    let all = rest(&mut w);
    assert!(!all.contains("cut off"), "{all}");
    assert_eq!(note.end(), Some(End::Finished));
    assert_eq!(End::Finished.outcome(), "");
}

#[test]
fn a_cut_after_a_tool_call_began_ends_like_any_other_cut() {
    let (mut w, note, tx, _) = watch(5_000, 5_000, true);
    tx.send(Some(b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0}]}}]}\n\n".to_vec())).unwrap();
    assert!(read_some(&mut w).contains("tool_calls"));
    tx.send(None).unwrap();
    let tail = rest(&mut w);
    assert_eq!(tail, CUT_EVENT, "a cut after a tool call began is asked about like any other");
    assert!(note.tools.load(Ordering::SeqCst));
}

fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(started.elapsed() < Duration::from_secs(3), "never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn quiet_says_so_after_the_threshold_and_goes_away_when_bytes_come() {
    let (mut w, note, tx, spy) = watch(5_000, 120, true);
    tx.send(Some(delta("1").into_bytes())).unwrap();
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        w.read_to_string(&mut all).unwrap();
        all
    });
    let (since, can_retry, _) = wait_for(|| spy.lines.lock().unwrap().first().map(|l| (l.0, l.1, ())));
    assert!(can_retry, "Pi asks again by itself");
    assert!(since.elapsed() >= Duration::from_millis(100), "the count starts at the last answer byte");
    assert_eq!(spy.cleared.load(Ordering::SeqCst), 0, "still quiet");
    tx.send(Some(format!("{}data: [DONE]\n\n", delta("2")).into_bytes())).unwrap();
    drop(tx);
    let text = reader.join().unwrap();
    assert!(text.contains("\"2\""), "the answer goes on: {text}");
    assert_eq!(spy.lines.lock().unwrap().len(), 1, "one line, not one per check");
    assert_eq!(spy.cleared.load(Ordering::SeqCst), 1, "the line went away");
    assert_eq!(note.end(), Some(End::Finished));
}

#[test]
fn upstream_keep_alives_do_not_reset_the_count() {
    let (mut w, _note, tx, spy) = watch(5_000, 150, true);
    tx.send(Some(delta("1").into_bytes())).unwrap();
    read_some(&mut w);
    let feeder = tx.clone();
    std::thread::spawn(move || {
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(50));
            if feeder.send(Some(b": ping\n\n".to_vec())).is_err() {
                return;
            }
        }
    });
    let started = Instant::now();
    while spy.lines.lock().unwrap().is_empty() {
        // Each read returns the comment; the count still runs.
        let _ = read_some(&mut w);
        assert!(started.elapsed() < Duration::from_secs(2), "never called quiet");
    }
    assert!(started.elapsed() < Duration::from_millis(900));
}

#[test]
fn the_first_byte_may_take_longer_than_the_gap_between_bytes() {
    let (mut w, _note, tx, spy) = watch(600, 100, true);
    let late = tx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        late.send(Some(delta("1").into_bytes())).unwrap();
        late.send(Some(b"data: [DONE]\n\n".to_vec())).unwrap();
    });
    drop(tx);
    let text = rest(&mut w);
    assert!(text.contains("\"1\""));
    assert!(spy.lines.lock().unwrap().is_empty(), "a slow first token is not called broken");
    assert!(Patience::for_target(true).first > Duration::from_secs(75), "a 75 s local first token is not broken");
    assert!(Patience::for_target(false).first <= Duration::from_secs(120), "told before Hermes's own cloud read timeout");
}

#[test]
fn a_press_ends_the_quiet_call_with_the_error_event_and_marks_it_pressed() {
    let (mut w, note, tx, spy) = watch(5_000, 100, true);
    tx.send(Some(delta("1 2").into_bytes())).unwrap();
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        w.read_to_string(&mut all).unwrap();
        all
    });
    let press = wait_for(|| spy.lines.lock().unwrap().first().map(|l| l.2.clone()));
    assert!(press.press(), "the first press counts");
    assert!(!press.press(), "a second press does nothing");
    let text = reader.join().unwrap();
    assert!(text.starts_with(&delta("1 2")) && text.ends_with(CUT_EVENT), "{text}");
    assert_eq!(note.end(), Some(End::QuietEnded));
    assert!(note.pressed.load(Ordering::SeqCst));
    drop(tx);
}

#[test]
fn stop_ends_a_quiet_call_without_an_error_event_or_a_press() {
    let (tx, rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let spy = Arc::new(Spy { lines: Mutex::new(Vec::new()), cleared: Arc::new(AtomicU64::new(0)), none: false, asked: AtomicU64::new(0) });
    let flag = stop.clone();
    let cfg = Quiet {
        patience: Patience { first: Duration::from_millis(50), between: Duration::from_millis(50) },
        accounts: spy.clone(),
        cancel: Arc::new(|| {}),
        on_cut: Arc::new(|_, _| {}),
        connected: Arc::new(|| true),
        end_upstream: Arc::new(|| {}),
        cancelled: Arc::new(move || flag.load(Ordering::SeqCst)),
    };
    let (mut w, note) = Watched::new(Box::new(Pipe(rx)), cfg);
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        let r = w.read_to_string(&mut all);
        (all, r.is_err())
    });
    wait_for(|| spy.lines.lock().unwrap().first().map(|_| ()));
    stop.store(true, Ordering::SeqCst);
    let (text, failed) = reader.join().unwrap();
    assert!(failed && !text.contains("cut off"));
    assert_eq!(note.end(), Some(End::QuietEnded));
    assert!(!note.pressed.load(Ordering::SeqCst));
    drop(tx);
}

#[test]
fn a_call_quiet_is_kept_alive_toward_the_harness_only_while_quiet() {
    // The comment is what keeps Pi's own idle timer from firing a retry under the question. It is
    // written by the call that is open, never by anything at rest.
    assert!(KEEP_ALIVE < Duration::from_secs(300) && KEEP_ALIVE >= Duration::from_secs(30));
}

#[test]
fn a_cut_at_any_byte_leaves_only_whole_events_and_then_one_clean_error() {
    let stream = format!("{}{}{}", delta("1 2 3"), delta("4 5 6"), delta("7 8 9")).into_bytes();
    for at in 0..stream.len() {
        let (mut w, note, tx, _) = watch(5_000, 5_000, true);
        tx.send(Some(stream[..at].to_vec())).unwrap();
        // Nothing at all (at 0) is already the end of the stream: its reader may have gone.
        let _ = tx.send(None);
        let text = rest(&mut w);
        assert!(text.ends_with(CUT_EVENT), "at {at}: {text}");
        let events: Vec<&str> = text.split("\n\n").filter(|e| !e.is_empty()).collect();
        for e in events {
            let json = e.strip_prefix("data: ").unwrap_or_else(|| panic!("at {at}: not an event: {e:?}"));
            serde_json::from_str::<serde_json::Value>(json).unwrap_or_else(|_| panic!("at {at}: half an event reached the harness: {e:?}"));
        }
        assert_eq!(note.end(), Some(End::ProviderCut));
    }
}

#[test]
fn a_finish_in_the_same_chunk_as_text_or_a_client_closing_at_done_is_a_finished_answer() {
    // finish_reason in the chunk that carries the last text, and no [DONE].
    let last = format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{"content":"end"},"finish_reason":"stop"}]}));
    let (mut w, note, tx, _) = watch(5_000, 5_000, true);
    tx.send(Some(last.clone().into_bytes())).unwrap();
    drop(tx);
    let text = rest(&mut w);
    assert!(!text.contains("cut off") && text.contains("end"), "{text}");
    assert_eq!(note.end(), Some(End::Finished));
    // The client goes away right after [DONE], before the provider closes: still finished.
    let (tx, rx) = mpsc::channel();
    let gone = Arc::new(AtomicBool::new(false));
    let flag = gone.clone();
    let spy = Arc::new(Spy { lines: Mutex::new(Vec::new()), cleared: Arc::new(AtomicU64::new(0)), none: false, asked: AtomicU64::new(0) });
    let cfg = Quiet {
        patience: Patience { first: Duration::from_secs(5), between: Duration::from_secs(5) },
        accounts: spy,
        cancel: Arc::new(|| {}),
        on_cut: Arc::new(|_, _| {}),
        connected: Arc::new(move || !flag.load(Ordering::SeqCst)),
        end_upstream: Arc::new(|| {}),
        cancelled: Arc::new(|| false),
    };
    let (mut w, note) = Watched::new(Box::new(Pipe(rx)), cfg);
    tx.send(Some(format!("{}data: [DONE]\n\n", delta("x")).into_bytes())).unwrap();
    assert!(read_some(&mut w).contains("x"));
    gone.store(true, Ordering::SeqCst);
    let mut buf = [0u8; 64];
    let _ = w.read(&mut buf);
    assert_eq!(note.end(), Some(End::Finished));
}

#[test]
fn a_desk_that_declines_the_line_is_asked_once_and_the_call_still_waits_without_spinning() {
    let (tx, rx) = mpsc::channel();
    let spy = Arc::new(Spy { lines: Mutex::new(Vec::new()), cleared: Arc::new(AtomicU64::new(0)), none: true, asked: AtomicU64::new(0) });
    let cfg = Quiet {
        patience: Patience { first: Duration::from_millis(50), between: Duration::from_millis(50) },
        accounts: spy.clone(),
        cancel: Arc::new(|| {}),
        on_cut: Arc::new(|_, _| {}),
        connected: Arc::new(|| true),
        end_upstream: Arc::new(|| {}),
        cancelled: Arc::new(|| false),
    };
    let (mut w, _note) = Watched::new(Box::new(Pipe(rx)), cfg);
    let reader = std::thread::spawn(move || {
        let mut all = String::new();
        w.read_to_string(&mut all).unwrap();
        all
    });
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(spy.asked.load(Ordering::SeqCst), 1, "the desk is asked once per quiet stretch");
    tx.send(Some(format!("{}data: [DONE]\n\n", delta("late")).into_bytes())).unwrap();
    drop(tx);
    assert!(reader.join().unwrap().contains("late"));
}

fn said(texts: &[&str]) -> serde_json::Value {
    let messages: Vec<_> = texts.iter().map(|t| serde_json::json!({"role":"user","content":t})).collect();
    serde_json::json!({"messages":messages})
}

fn kept(agent: &str, goal: &serde_json::Value, turn: Option<(u64, u32)>, drops: u8) -> Cut {
    Cut {
        agent: agent.into(), turn, digest: digest(goal).unwrap(), requested: "home/m".into(),
        answered: "home/m".into(), base_url: "http://x".into(), pressed: false, drops, at: Instant::now(),
    }
}

/// Drop, drop, a helper, then the harness asks again: the helper must not use up the turn's cut.
#[test]
fn a_helpers_request_leaves_the_turns_cut_in_place() {
    let cuts = Cuts::default();
    let goal = said(&["count to 400"]);
    let helper = said(&["Title this chat"]);
    cuts.record(kept("pi:main", &goal, Some((1, 1)), 2));
    // The helper's own drop is kept beside it, not over it.
    cuts.record(kept("pi:main", &helper, Some((1, 1)), 1));
    assert!(cuts.take("pi:main", Some((1, 1)), &said(&["something else"])).is_none());
    assert!(cuts.take("pi:main", Some((2, 1)), &goal).is_none(), "another turn's request is not the ask");
    let helper_ask = cuts.take("pi:main", Some((1, 1)), &helper).unwrap();
    assert_eq!(helper_ask.drops, 1);
    let ask = cuts.take("pi:main", Some((1, 1)), &goal).expect("still there: it is held, not sent a third time unasked");
    assert_eq!(ask.drops, 2);
    assert!(cuts.take("pi:main", Some((1, 1)), &goal).is_none(), "used up once taken");
}

#[test]
fn a_mark_is_only_the_cut_turns_and_a_mismatch_never_deletes_it() {
    let cuts = Cuts::default();
    let goal = said(&["count to 400"]);
    cuts.mark("pi", &goal, Some((1, 1)), None);
    // The same turn's main request, and an unattributed one with the goal as its last word.
    assert!(cuts.is_marked("pi", Some((1, 1)), None, &goal));
    assert!(cuts.is_marked("pi", None, None, &goal));
    // A helper that carries the chat's history is not the cut turn, attributed or not (it passes).
    let history = said(&["count to 400", "Title this chat"]);
    assert!(!cuts.is_marked("pi", None, None, &history));
    assert!(!cuts.is_marked("pi", Some((1, 1)), None, &history));
    // Another chat with the same words: it passes, and the mark stays.
    assert!(!cuts.is_marked("pi", Some((2, 1)), None, &goal));
    assert!(cuts.is_marked("pi", Some((1, 1)), None, &goal), "a mismatch deleted the mark");
    // Another harness's request is not it.
    assert!(!cuts.is_marked("hermes", None, None, &goal));
    // The same run's later attempt clears it.
    assert!(!cuts.is_marked("pi", Some((1, 2)), None, &goal));
    assert!(!cuts.is_marked("pi", Some((1, 1)), None, &goal));
}

#[test]
fn hermes_continuation_is_the_cut_turns_whoever_it_is_attributed_to() {
    let cuts = Cuts::default();
    let goal = said(&["count to 400"]);
    cuts.mark("hermes", &goal, Some((1, 1)), None);
    let nudge = serde_json::json!({"messages":[
        {"role":"user","content":"count to 400"},
        {"role":"assistant","content":"1 2 3"},
        {"role":"user","content":"[System: The previous response was cut off by a network error. Continue.]"}]});
    assert!(cuts.is_continuation("hermes", &nudge));
    assert!(!cuts.is_continuation("pi", &nudge));
    assert!(!cuts.is_continuation("hermes", &said(&["count to 400", "Title this chat"])));
    assert!(!cuts.is_continuation("hermes", &said(&["other goal", "[System: The previous response was cut off by a network error. Continue.]"])));
}

const NUDGE: &str = "[System: The previous response was cut off by a network error. Continue.]";

/// Messages as Hermes really sends them: recalled memory after the person's words, the reset preface
/// that puts them after a colon, and content as parts.
fn hermes_goal(shape: &str) -> serde_json::Value {
    let words = "count to 400";
    let text = match shape {
        "memory" => format!("{words}\n\n[Recalled from memory: the person likes round numbers.]"),
        "reset" => format!("Earlier: person: hi\n\nNow the person says: {words}"),
        _ => words.to_string(),
    };
    if shape == "parts" {
        return serde_json::json!({"messages":[{"role":"user","content":[{"type":"text","text":words},{"type":"text","text":"more"}]}]});
    }
    serde_json::json!({"messages":[{"role":"system","content":"s"},{"role":"user","content":text}]})
}

fn label(turn: u64, attempt: u32) -> Label {
    Label { turn, attempt: Some(attempt) }
}

#[test]
fn a_labelled_request_is_its_runs_whatever_its_text_says() {
    for shape in ["memory", "reset", "parts", "plain"] {
        let cuts = Cuts::default();
        let goal = hermes_goal(shape);
        cuts.mark("hermes", &goal, Some((7, 1)), Some(label(7, 1)));
        assert!(cuts.has_run("hermes", 7), "{shape}");
        // The cut run's own request, with the words in any shape, and its continuation.
        assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &goal), "{shape}");
        let nudge = serde_json::json!({"messages":[
            {"role":"user","content":"count to 400\n\n[Recalled from memory: x]"},
            {"role":"assistant","content":"1 2 3"}, {"role":"user","content":NUDGE}]});
        assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &nudge), "{shape}: the continuation is labelled and refused by its label");
        // Another run's request with the very same words passes, and the mark stays.
        assert!(!cuts.is_marked("hermes", Some((8, 1)), Some(label(8, 1)), &goal), "{shape}");
        assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &goal), "{shape}: a mismatch deleted the mark");
        // A request without a label is not this run's by its words: the mark is a labelled one.
        assert!(!cuts.is_marked("hermes", None, None, &goal), "{shape}: a helper of a labelled run passes");
        assert!(!cuts.is_marked("hermes", Some((8, 1)), None, &goal), "{shape}");
        // The run's later attempt (a higher one in the label) passes; a late older one still does not.
        assert!(!cuts.is_marked("hermes", None, Some(label(7, 2)), &goal), "{shape}");
        assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &goal), "{shape}: 7.1 after 7.2 was sent");
    }
}

#[test]
fn the_labels_forms_and_garbage() {
    let ok = |s: &str| Label::parse(s);
    assert_eq!(ok("7"), Some(Label { turn: 7, attempt: None }));
    assert_eq!(ok("7.2"), Some(label(7, 2)));
    assert_eq!(ok("18446744073709551615"), Some(Label { turn: u64::MAX, attempt: None }));
    assert_eq!(ok("7.123456789"), Some(label(7, 123_456_789)));
    for bad in [
        "", " ", ".", "7.", ".2", "7.2.3", "7..2", "+7", "-7", "7 .2", "7. 2", "7,2", "0x7", "７", "7.２", "7e1", "a", "7.a",
        "18446744073709551616", "123456789012345678901", "7.1234567890", "7.99999999999999999999",
    ] {
        assert_eq!(ok(bad), None, "{bad:?} is no label");
    }
}

#[test]
fn a_late_older_attempt_is_refused_also_after_the_new_attempt_was_claimed_and_the_new_one_passes() {
    let cuts = Cuts::default();
    let goal = hermes_goal("memory");
    cuts.mark("hermes", &goal, Some((7, 1)), Some(label(7, 1)));
    // 7.2 is claimed (the run is in flight again); nothing of 7.2 has been sent. 7.1 is late.
    assert!(cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 1)), &goal), "7.1 after 7.2 was claimed");
    assert!(cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 1)), &goal), "and again");
    // The same attempt is the same call asked again.
    assert!(cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 1)), &goal));
    // 7.2 still passes afterwards, every time; 7.1 is refused also between its requests.
    for _ in 0..3 {
        assert!(!cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 2)), &goal), "7.2 passes");
        assert!(cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 1)), &goal), "7.1 after 7.2's request");
    }
    // A lower attempt than the one cut is refused too.
    cuts.mark("hermes", &goal, Some((7, 3)), Some(label(7, 3)));
    assert!(cuts.is_marked("hermes", None, Some(label(7, 2)), &goal));
    assert!(cuts.is_marked("hermes", None, Some(label(7, 3)), &goal));
    assert!(!cuts.is_marked("hermes", None, Some(label(7, 4)), &goal));
}

#[test]
fn an_attempt_is_compared_with_the_cut_calls_label_never_with_the_leases_generation() {
    let cuts = Cuts::default();
    let goal = hermes_goal("plain");
    // 7.1 was cut after its lease moved to generation 2 (a reconnected adapter, no new attempt): the
    // host's own turn says (7, 2), the label still says 7.1.
    cuts.mark("hermes", &goal, Some((7, 2)), Some(label(7, 1)));
    assert!(cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 1)), &goal), "7.1 is still refused");
    assert!(cuts.is_marked("hermes", Some((7, 3)), Some(label(7, 1)), &goal), "whatever the lease says");
    assert!(!cuts.is_marked("hermes", Some((7, 2)), Some(label(7, 2)), &goal), "7.2 is the new attempt's");
}

#[test]
fn a_label_without_an_attempt_is_not_newer_than_any_cut() {
    let cuts = Cuts::default();
    let goal = hermes_goal("plain");
    cuts.mark("hermes", &goal, None, Some(Label { turn: 7, attempt: None }));
    assert!(cuts.is_marked("hermes", None, Some(Label { turn: 7, attempt: None }), &goal));
    assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &goal), "cannot be told: refused");
    let cuts = Cuts::default();
    cuts.mark("hermes", &goal, None, Some(label(7, 2)));
    assert!(cuts.is_marked("hermes", None, Some(Label { turn: 7, attempt: None }), &goal), "cannot be told: refused");
}

#[test]
fn a_later_cut_of_an_older_attempt_never_lowers_what_is_refused() {
    let cuts = Cuts::default();
    let goal = hermes_goal("plain");
    cuts.mark("hermes", &goal, None, Some(label(7, 2)));
    cuts.mark("hermes", &goal, None, Some(label(7, 1)));
    assert!(cuts.is_marked("hermes", None, Some(label(7, 2)), &goal), "7.2 stays refused");
    assert!(!cuts.is_marked("hermes", None, Some(label(7, 3)), &goal));
}

#[test]
fn a_label_of_another_harness_or_a_run_never_cut_marks_nothing() {
    let cuts = Cuts::default();
    let goal = hermes_goal("memory");
    cuts.mark("hermes", &goal, Some((7, 1)), Some(label(7, 1)));
    assert!(!cuts.has_run("pi", 7), "another harness's run");
    assert!(!cuts.has_run("hermes", 8), "a run that was never cut");
    assert!(!cuts.is_marked("pi", None, Some(label(7, 1)), &goal));
    assert!(!cuts.is_marked("hermes", None, Some(label(9, 1)), &goal));
}

#[test]
fn a_cut_without_a_label_is_read_by_its_words_and_one_with_a_label_is_not() {
    let cuts = Cuts::default();
    let goal = said(&["count to 400"]);
    cuts.mark("hermes", &goal, Some((1, 1)), None);
    let nudge = serde_json::json!({"messages":[
        {"role":"user","content":"count to 400"}, {"role":"assistant","content":"1 2 3"}, {"role":"user","content":NUDGE}]});
    assert!(cuts.is_continuation("hermes", &nudge), "no label on the cut: the words decide, as before");
    // The same cut under a label: only a label says whose a request is.
    let cuts = Cuts::default();
    cuts.mark("hermes", &goal, Some((1, 1)), Some(label(1, 1)));
    assert!(!cuts.is_continuation("hermes", &nudge), "a labelled run's continuation carries its label");
    assert!(!cuts.is_marked("hermes", None, None, &goal));
}

#[test]
fn a_continuation_with_its_content_as_parts_is_read_like_one_with_a_string() {
    let cuts = Cuts::default();
    let goal = said(&["count to 400"]);
    cuts.mark("hermes", &goal, Some((1, 1)), None);
    let parts = serde_json::json!({"messages":[
        {"role":"user","content":[{"type":"text","text":"count to 400"}]},
        {"role":"assistant","content":"1 2 3"},
        {"role":"user","content":[{"type":"text","text":NUDGE}]}]});
    assert!(cuts.is_continuation("hermes", &parts));
}

#[test]
fn two_other_chats_of_hermes_are_never_refused_for_a_cut_runs_words() {
    let cuts = Cuts::default();
    let goal = hermes_goal("memory");
    cuts.mark("hermes", &goal, Some((7, 1)), Some(label(7, 1)));
    for (run, attempt) in [(8, 1), (9, 1)] {
        assert!(!cuts.is_marked("hermes", Some((run, attempt)), Some(label(run as u64, 1)), &goal), "chat {run}");
    }
    assert!(!cuts.is_marked("hermes", None, None, &goal), "a helper");
    assert!(cuts.is_marked("hermes", None, Some(label(7, 1)), &goal), "and the cut run's mark is where it was");
}

#[test]
fn a_mark_without_a_user_message_is_kept_when_a_label_names_the_run() {
    let cuts = Cuts::default();
    cuts.mark("hermes", &serde_json::json!({"messages":[]}), Some((7, 1)), Some(label(7, 1)));
    assert!(cuts.has_run("hermes", 7));
    let cuts = Cuts::default();
    cuts.mark("hermes", &serde_json::json!({"messages":[]}), Some((7, 1)), None);
    assert!(!cuts.has_run("hermes", 7), "nothing to know it by");
}

#[test]
fn a_sign_of_life_from_the_translation_counts_as_part_of_the_answer_and_the_gateways_own_keep_alive_does_not() {
    assert!(Scan::default().feed(b": working\n\n"), "the translation's comment is a sign of life");
    assert!(!Scan::default().feed(b": keep-alive\n\n"));
    assert!(!Scan::default().feed(b": ping\n\n"));
    let (mut w, _note, tx, spy) = watch(5_000, 150, true);
    tx.send(Some(delta("1").into_bytes())).unwrap();
    read_some(&mut w);
    let feeder = tx.clone();
    std::thread::spawn(move || {
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(50));
            if feeder.send(Some(b": working\n\n".to_vec())).is_err() {
                return;
            }
        }
        let _ = feeder.send(Some(b"data: [DONE]\n\n".to_vec()));
    });
    drop(tx);
    let text = rest(&mut w);
    assert!(text.contains("[DONE]"));
    assert!(spy.lines.lock().unwrap().is_empty(), "400 ms of signs of life every 50 ms is not 150 ms of quiet");
}
