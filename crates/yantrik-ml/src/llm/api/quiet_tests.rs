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
