use std::io::{BufRead, Write};
use std::os::unix::net::{UnixListener, UnixStream};

use super::*;

/// A socket that answers each connection with `serve(stream)`, after reading the question line.
fn proxy(name: &str, serve: impl Fn(&mut UnixStream) + Send + 'static) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-egress-line-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("control");
    let listener = UnixListener::bind(&path).unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut line = String::new();
            std::io::BufReader::new(&stream).read_line(&mut line).unwrap();
            serve(&mut stream);
        }
    });
    path
}

#[test]
fn an_answer_in_time_is_its_line() {
    let socket = proxy("whole", |s| s.write_all(b"{\"ok\":true}\n").unwrap());
    assert_eq!(ask(&socket, "{}", TOTAL, MOST).as_deref(), Some("{\"ok\":true}"));
    assert_eq!(ask(&socket.with_file_name("nowhere"), "{}", TOTAL, MOST), None);
}

#[test]
fn a_proxy_that_trickles_is_given_500_ms_in_all_not_500_ms_for_each_read() {
    let socket = proxy("trickle", |s| {
        for _ in 0..40 {
            if s.write_all(b" ").is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = s.write_all(b"{}\n");
    });
    let began = Instant::now();
    assert_eq!(ask(&socket, "{}", TOTAL, MOST), None, "a byte every 100 ms is no answer in 500 ms");
    assert!(began.elapsed() < Duration::from_millis(900), "one limit for the whole answer: {:?}", began.elapsed());
}

#[test]
fn an_answer_over_64_kib_is_no_answer_and_is_not_read_to_its_end() {
    let socket = proxy("big", |s| {
        let block = vec![b'a'; 8192];
        for _ in 0..64 {
            if s.write_all(&block).is_err() {
                return;
            }
        }
        let _ = s.write_all(b"\n");
    });
    assert_eq!(ask(&socket, "{}", TOTAL, MOST), None);
    let line = proxy("exact", |s| s.write_all(&[b"{\"p\":\"".as_slice(), &vec![b'a'; 1000], b"\"}\n".as_slice()].concat()).unwrap());
    assert!(ask(&line, "{}", TOTAL, MOST).is_some_and(|l| l.len() > 1000));
    assert_eq!(ask(&line, "{}", TOTAL, 500), None, "the size is a parameter, and over it is no answer");
}

#[test]
fn a_line_that_never_ends_or_a_proxy_that_closes_is_no_answer() {
    let silent = proxy("silent", |_| std::thread::sleep(Duration::from_millis(900)));
    let began = Instant::now();
    assert_eq!(ask(&silent, "{}", TOTAL, MOST), None);
    assert!(began.elapsed() < Duration::from_millis(900), "{:?}", began.elapsed());
    let no_end = proxy("noend", |s| s.write_all(b"{\"ok\":true}").unwrap());
    assert_eq!(ask(&no_end, "{}", TOTAL, MOST), None, "a line with no end is not an answer");
}
