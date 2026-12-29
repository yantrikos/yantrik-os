//! Round 3, item 1: silence is not a broken line. While the model thinks or a tool call is held back, the stream writes a comment line
//! the desktop counts as a sign of life, one a second at most; the minds' own read limits (180 s) never fire on a model that works long.

use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::json;

use super::stand_in::*;
use super::{chat, Kept};

fn ask() -> serde_json::Value {
    json!({"model": "claude-sonnet-5-6", "stream": true, "messages": [{"role": "user", "content": "q"}]})
}

fn through(stand: &StandIn, beat: Duration) -> String {
    let kept = Kept::default();
    let mut ctx = ctx(&kept);
    ctx.beat = beat;
    let reply = chat(stand, &ctx, BASE, Some(KEY), ask().to_string().as_bytes()).unwrap().unwrap();
    text_of(reply)
}

fn comments(text: &str) -> usize {
    text.lines().filter(|l| l.starts_with(": ")).count()
}

#[test]
fn a_ping_an_empty_delta_and_a_held_tool_piece_each_write_a_comment_line() {
    let mut p = start(10, 0, 0);
    p.extend(ping());
    p.extend(event("content_block_start", json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}})));
    p.extend(event("content_block_delta", json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}})));
    p.extend(event("content_block_stop", json!({"type":"content_block_stop","index":0})));
    p.extend(tool_block(1, "toolu_a", "read", &["{\"a\":", "1}"]).into_iter().flatten().collect::<Vec<u8>>());
    p.extend(end("tool_use", 5).into_iter().flatten().collect::<Vec<u8>>());
    let stand = StandIn::saying(vec![Say::Events(vec![p])]);
    let text = through(&stand, Duration::ZERO);
    // One for the ping, one for the empty delta, three for the held tool pieces (the call, two pieces of its arguments).
    assert!(comments(&text) >= 5, "{text}");
    // They stand before the held pieces are let go (the stop reason), and none of them is data.
    let first_call = text.find("tool_calls").unwrap();
    assert!(text[..first_call].contains(": "), "a sign of life came before the held call: {text}");
}

#[test]
fn at_most_one_comment_a_second_whatever_arrives() {
    let mut p = start(10, 0, 0);
    for _ in 0..40 {
        p.extend(ping());
    }
    p.extend(text_block(0, "ok").into_iter().flatten().collect::<Vec<u8>>());
    p.extend(end("end_turn", 2).into_iter().flatten().collect::<Vec<u8>>());
    let stand = StandIn::saying(vec![Say::Events(vec![p])]);
    let text = through(&stand, Duration::from_secs(1));
    assert_eq!(comments(&text), 1, "forty pings in a moment are one sign of life: {text}");
    assert!(text.contains("[DONE]"));
}

#[test]
fn no_comment_carries_any_content() {
    let mut p = start(10, 0, 0);
    p.extend(thinking_block(0, "SECRET-THOUGHT", "SIG").into_iter().flatten().collect::<Vec<u8>>());
    p.extend(tool_block(1, "toolu_a", "read", &["{\"path\":\"SECRET-ARG\"}"]).into_iter().flatten().collect::<Vec<u8>>());
    p.extend(end("tool_use", 5).into_iter().flatten().collect::<Vec<u8>>());
    let stand = StandIn::saying(vec![Say::Events(vec![p])]);
    let text = through(&stand, Duration::ZERO);
    for line in text.lines().filter(|l| l.starts_with(':')) {
        assert!(!line.contains("SECRET") && !line.contains("toolu_a") && !line.contains("SIG"), "{line}");
    }
    assert!(comments(&text) > 0);
}

/// A reader as a mind's socket is: a read that waits longer than its limit is the end of the call.
struct Idle<R> {
    inner: R,
    limit: Duration,
    longest: Duration,
}

impl<R: Read> Read for Idle<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let at = Instant::now();
        let n = self.inner.read(buf);
        self.longest = self.longest.max(at.elapsed());
        if at.elapsed() > self.limit {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "no byte within the mind's limit"));
        }
        n
    }
}

#[test]
fn a_model_that_works_longer_than_the_minds_limit_ends_normally_and_the_reader_never_waits_that_long() {
    // The mind gives up after 180 s without a byte; here the limit is 400 ms and the model works 1.8 s between its few events.
    let mut p = Vec::new();
    p.extend(start(10, 0, 0));
    for _ in 0..12 {
        p.extend(ping());
    }
    p.extend(text_block(0, "done").into_iter().flatten().collect::<Vec<u8>>());
    p.extend(end("end_turn", 2).into_iter().flatten().collect::<Vec<u8>>());
    // Each event arrives 150 ms after the one before.
    let pieces: Vec<Vec<u8>> = p.split_inclusive(|b| *b == b'\n').fold((Vec::<Vec<u8>>::new(), Vec::<u8>::new()), |(mut all, mut cur), line| {
        cur.extend_from_slice(line);
        if cur.ends_with(b"\n\n") {
            all.push(std::mem::take(&mut cur));
        }
        (all, cur)
    }).0;
    let stand = StandIn::saying(vec![Say::Slow(pieces, Duration::from_millis(150))]);
    let kept = Kept::default();
    let mut c = ctx(&kept);
    c.beat = Duration::from_millis(100);
    let reply = chat(&stand, &c, BASE, Some(KEY), ask().to_string().as_bytes()).unwrap().unwrap();
    let mut mind = Idle { inner: reply.body, limit: Duration::from_millis(400), longest: Duration::ZERO };
    let mut text = String::new();
    let read = mind.read_to_string(&mut text);
    assert!(read.is_ok(), "the reader gave up after {:?}: {read:?}", mind.longest);
    assert!(text.contains("done") && text.contains("[DONE]"), "{text}");
    assert!(mind.longest < Duration::from_millis(400));
}
