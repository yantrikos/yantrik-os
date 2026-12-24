//! A call that is quiet about bodies (#1828): the mail judge asks a model with the text of a person's mail, and a
//! server that sends its input back in an error must not put that text in a log line or in the error.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;

const MARK: &str = "ZZMAILMARKERZZ";

/// A server that answers every request with `status`, sending the request's own body back as the error.
fn echoing(status: u16) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        // A 400 may be asked again once without a refused parameter: answer whatever comes, up to a few.
        listener.set_nonblocking(false).unwrap();
        for _ in 0..4 {
            let Ok((mut s, _)) = listener.accept() else { return };
            s.set_read_timeout(Some(std::time::Duration::from_millis(400))).unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                if String::from_utf8_lossy(&got).contains(MARK) && got.windows(2).any(|w| w == b"}}") {
                    break;
                }
            }
            let all = String::from_utf8_lossy(&got).into_owned();
            let echoed = all.split_once("\r\n\r\n").map_or(all.clone(), |(_, body)| body.to_string());
            let body = serde_json::json!({ "error": { "message": echoed, "code": "bad" } }).to_string();
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, served)
}

fn log_all(sink: Arc<Mutex<Vec<u8>>>) -> impl tracing::Subscriber + Send + Sync {
    struct Lines(Arc<Mutex<Vec<u8>>>);
    impl tracing::Subscriber for Lines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, e: &tracing::Event<'_>) {
            struct V<'a>(&'a mut Vec<u8>);
            impl tracing::field::Visit for V<'_> {
                fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                    let _ = write!(self.0, "{}={:?} ", f.name(), v);
                }
            }
            let mut line = Vec::new();
            e.record(&mut V(&mut line));
            let mut sink = self.0.lock().unwrap();
            sink.extend_from_slice(&line);
            sink.push(b'\n');
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    Lines(sink)
}

/// What a call logged and what its error said, for a server that sends the input back with `status`.
fn asked(status: u16, quiet: bool) -> (String, String) {
    let (url, served) = echoing(status);
    let mut llm = ApiLLM::new(url, Some("fake-token".into()), "some-model").for_gateway();
    if quiet {
        llm = llm.quiet_about_bodies();
    }
    let sink = Arc::new(Mutex::new(Vec::new()));
    let config = GenerationConfig { max_tokens: 20, temperature: 0.0, ..Default::default() };
    let said = tracing::subscriber::with_default(log_all(sink.clone()), || llm.chat(&[ChatMessage::user(&format!("a mail {MARK}"))], &config, None));
    drop(served);
    let error = format!("{:#} {:?}", said.err().expect("the server refused"), "");
    let log = String::from_utf8_lossy(&sink.lock().unwrap()).into_owned();
    (log, error)
}

#[test]
fn without_the_setting_the_body_an_error_sends_back_is_logged() {
    // The ordinary call keeps its first 200 characters in the log: that is what the setting is for.
    let (log, _) = asked(500, false);
    assert!(log.contains(MARK), "this test must see the leak it guards against: {log}");
}

#[test]
fn a_quiet_call_logs_status_and_sizes_only_and_its_error_holds_no_body() {
    for status in [500, 400, 403, 429] {
        let (log, error) = asked(status, true);
        assert!(!log.contains(MARK), "{status}: {log}");
        assert!(!error.contains(MARK), "{status}: {error}");
        assert!(log.contains(&status.to_string()), "the status is logged: {log}");
        assert!(log.contains("bytes"), "and a size: {log}");
    }
}

#[test]
fn the_home_only_call_carries_its_header_and_an_ordinary_one_does_not() {
    let sent = |home: bool| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let got = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.set_read_timeout(Some(std::time::Duration::from_millis(500))).unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            let _ = write!(s, "HTTP/1.1 500 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            String::from_utf8_lossy(&got).to_ascii_lowercase()
        });
        let mut llm = ApiLLM::new(url, Some("t".into()), "m").for_gateway().quiet_about_bodies();
        if home {
            llm = llm.home_only();
        }
        let _ = llm.chat(&[ChatMessage::user("hi")], &GenerationConfig::default(), None);
        got.join().unwrap()
    };
    assert!(sent(true).contains(&format!("{}: 1", crate::asked::HOME_ONLY_HEADER)));
    assert!(!sent(false).contains(crate::asked::HOME_ONLY_HEADER));
}

// ---- Quiet means quiet: no log line and no error holds what a reply said ----

/// A server that answers every request with `status`, `content_type` and `body`, as it is written.
fn answering(status: u16, content_type: &'static str, body: String) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let served = std::thread::spawn(move || {
        for _ in 0..4 {
            let Ok((mut s, _)) = listener.accept() else { return };
            s.set_read_timeout(Some(std::time::Duration::from_millis(400))).unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let length = head.to_ascii_lowercase().split("content-length:").nth(1)
                        .and_then(|l| l.split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0);
                    if rest.len() >= length {
                        break;
                    }
                }
            }
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, served)
}

#[derive(Clone, Copy)]
enum Way {
    Whole,
    Stream,
    Ollama,
}

/// What `llm` logged, and what came back (answer fields and error together), for one chat.
fn chatted(llm: ApiLLM, way: Way) -> (String, String) {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let config = GenerationConfig { max_tokens: 20, temperature: 0.0, ..Default::default() };
    let messages = [ChatMessage::user("a mail")];
    let said = tracing::subscriber::with_default(log_all(sink.clone()), || match way {
        Way::Stream => llm.chat_streaming(&messages, &config, None, &mut |_| {}),
        Way::Whole | Way::Ollama => llm.chat(&messages, &config, None),
    });
    let back = match said {
        // An answer is the caller's to read: only that it came is kept here, and only an error is searched.
        Ok(r) => format!("answered with {} tool calls", r.api_tool_calls.len()),
        Err(e) => format!("{e:#} {e:?}"),
    };
    let log = String::from_utf8_lossy(&sink.lock().unwrap()).into_owned();
    (log, back)
}

fn server_says(status: u16, content_type: &'static str, body: String, way: Way, quiet: bool) -> (String, String) {
    let (url, served) = answering(status, content_type, body);
    let mut llm = match way {
        Way::Ollama => ApiLLM::with_flavor(&url, Some("fake-token".into()), "some-model", true),
        _ => ApiLLM::new(url, Some("fake-token".into()), "some-model").for_gateway(),
    };
    if quiet {
        llm = llm.quiet_about_bodies();
    }
    let out = chatted(llm, way);
    drop(served);
    out
}

fn whole(message: serde_json::Value, finish: &str) -> String {
    serde_json::json!({"choices": [{"message": message, "finish_reason": finish}]}).to_string()
}

fn sse(chunks: &[serde_json::Value]) -> String {
    let mut s: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
    s.push_str("data: [DONE]\n\n");
    s
}

/// Every reply a server can put the marker in, as (what it is, status, content type, body, how it is asked).
fn replies() -> Vec<(&'static str, u16, &'static str, String, Way)> {
    let bad_call = serde_json::json!([{"id": "c1", "type": "function", "function": {"name": format!("tool_{MARK}"), "arguments": format!("not json {MARK}")}}]);
    let thought = |t: &str| serde_json::json!({"content": "", "reasoning_content": t, "reasoning": t});
    vec![
        ("a whole answer whose tool call is not JSON", 200, "application/json", whole(serde_json::json!({"content": "", "tool_calls": bad_call}), "tool_calls"), Way::Whole),
        ("a streamed answer whose tool call is not JSON", 200, "text/event-stream", sse(&[serde_json::json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": format!("tool_{MARK}"), "arguments": format!("not json {MARK}")}}]}}]})]), Way::Stream),
        ("a whole reply of thinking only", 200, "application/json", whole(thought(MARK), &format!("stop-{MARK}")), Way::Whole),
        ("a streamed reply of thinking only", 200, "text/event-stream", sse(&[serde_json::json!({"choices": [{"delta": {"reasoning_content": MARK}, "finish_reason": format!("stop-{MARK}")}]})]), Way::Stream),
        ("an error event in a stream", 200, "text/event-stream", sse(&[serde_json::json!({"error": {"message": format!("rejected {MARK}")}})]), Way::Stream),
        ("an error body from the Ollama path", 500, "application/json", serde_json::json!({"error": format!("failed {MARK}")}).to_string(), Way::Ollama),
        ("an error body of a 400 that names no parameter", 400, "application/json", serde_json::json!({"error": {"message": format!("bad {MARK}")}}).to_string(), Way::Whole),
        ("an error body that is not JSON", 502, "text/html", format!("<html>{MARK}</html>"), Way::Whole),
    ]
}

#[test]
fn a_quiet_call_logs_nothing_a_reply_said_and_its_error_holds_none_of_it() {
    let mut leaks = Vec::new();
    for (what, status, kind, body, way) in replies() {
        let (log, back) = server_says(status, kind, body, way, true);
        if log.contains(MARK) {
            leaks.push(format!("{what}: a log line holds the reply: {log}"));
        }
        if back.contains(MARK) {
            leaks.push(format!("{what}: the error holds it: {back}"));
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}

#[test]
fn without_the_setting_what_a_reply_said_is_logged_as_it_was() {
    // The places that log a reply's words when not quiet, and keep doing so: a call that is not about a mail.
    let mut leaks = Vec::new();
    for (what, status, kind, body, way) in replies() {
        let (log, back) = server_says(status, kind, body, way, false);
        if log.contains(MARK) || back.contains(MARK) {
            leaks.push(what);
        }
    }
    for expected in [
        "a whole answer whose tool call is not JSON",
        "a streamed answer whose tool call is not JSON",
        "an error event in a stream",
        "an error body from the Ollama path",
    ] {
        assert!(leaks.contains(&expected), "{expected} is logged or said when not quiet, as before: {leaks:?}");
    }
}

#[test]
fn a_quiet_call_still_says_that_a_tool_call_was_unreadable_and_that_it_thought() {
    let (_, status, kind, body, way) = replies().remove(0);
    let (log, back) = server_says(status, kind, body, way, true);
    assert!(log.contains("not JSON"), "the count is still logged: {log}");
    assert!(back.contains("answered with 1 tool calls"), "the answer is returned whole: {back}");
    let (_, status, kind, body, way) = replies().remove(2);
    let (log, back) = server_says(status, kind, body, way, true);
    assert!(log.contains("thought"), "{log}");
    assert!(back.contains("gave no answer"), "{back}");
}
