//! RUSTSEC-2026-0724: one D-Bus message with a header field this library does not know made
//! `zbus` before 6.9.0 stop reading its connection for good. The program went on and heard
//! nothing more. The specification asks a reader to skip such a field, so a connection that is
//! sent one has to go on answering.
//!
//! Two ends of a socket pair, no bus (`p2p`): one is a `zbus` server with a method, the other is
//! this test, writing the wire bytes by hand, because `zbus` itself would not write the field.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

struct Echo;

#[zbus::interface(name = "org.example.Echo")]
impl Echo {
    fn ping(&self) -> u32 {
        42
    }
}

fn pad(buf: &mut Vec<u8>, to: usize) {
    while !buf.len().is_multiple_of(to) {
        buf.push(0);
    }
}

fn string_field(buf: &mut Vec<u8>, code: u8, sig: u8, text: &str) {
    pad(buf, 8);
    buf.extend([code, 1, sig, 0]);
    pad(buf, 4);
    buf.extend((text.len() as u32).to_le_bytes());
    buf.extend(text.as_bytes());
    buf.push(0);
}

/// A method call to `Echo.Ping` with no body, carrying `extra` as well: header fields are
/// `(code, variant)` pairs, and `extra` is one the specification does not name.
fn ping_with_field(serial: u32, extra: Option<(u8, u32)>) -> Vec<u8> {
    let mut fields = Vec::new();
    string_field(&mut fields, 1, b'o', "/org/example");
    string_field(&mut fields, 2, b's', "org.example.Echo");
    string_field(&mut fields, 3, b's', "Ping");
    if let Some((code, value)) = extra {
        pad(&mut fields, 8);
        fields.extend([code, 1, b'u', 0]);
        fields.extend(value.to_le_bytes());
    }
    let mut msg = vec![b'l', 1, 0, 1];
    msg.extend(0u32.to_le_bytes()); // body length
    msg.extend(serial.to_le_bytes());
    msg.extend((fields.len() as u32).to_le_bytes());
    msg.extend(fields);
    pad(&mut msg, 8);
    msg
}

/// What the server writes, up to the end of its first whole message; `None` when it writes
/// nothing more.
fn read_reply(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let mut got = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => got.extend(&chunk[..n]),
            Err(_) => return None, // the read timed out: nothing came
        }
        if got.len() >= 16 {
            let body = u32::from_le_bytes(got[4..8].try_into().unwrap()) as usize;
            let fields = u32::from_le_bytes(got[12..16].try_into().unwrap()) as usize;
            let header = (16 + fields).next_multiple_of(8);
            if got.len() >= header + body {
                return Some(got);
            }
        }
    }
}

fn ping(stream: &mut UnixStream, serial: u32, extra: Option<(u8, u32)>) -> Option<u32> {
    stream.write_all(&ping_with_field(serial, extra)).unwrap();
    let reply = read_reply(stream)?;
    assert_eq!(reply[1], 2, "a method return, not an error: {reply:?}");
    Some(u32::from_le_bytes(reply[reply.len() - 4..].try_into().unwrap()))
}

#[test]
fn a_connection_sent_an_unknown_header_field_goes_on_answering() {
    let (mut mine, theirs) = UnixStream::pair().unwrap();
    mine.set_read_timeout(Some(Duration::from_secs(5))).unwrap();

    // Served by a thread of its own: a connection is driven by the thread inside `block_on`, and
    // it ends when the other end of the pair is dropped.
    let server = std::thread::spawn(move || {
        zbus::block_on(async {
            let connection = zbus::connection::Builder::unix_stream(theirs)
                .server("0123456789abcdef0123456789abcdef")
                .p2p()
                .serve_at("/org/example", Echo)
                .build()
                .await
                .unwrap();
            connection.closed().await;
        })
    });

    // The handshake a client does: EXTERNAL with our own uid, then BEGIN.
    let uid = unsafe { libc::geteuid() }.to_string();
    let hex: String = uid.bytes().map(|b| format!("{b:02x}")).collect();
    mine.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).unwrap();
    let mut line = Vec::new();
    while !line.ends_with(b"\r\n") {
        let mut b = [0u8; 1];
        assert_eq!(mine.read(&mut b).unwrap(), 1, "the server closed during the handshake");
        line.push(b[0]);
    }
    assert!(line.starts_with(b"OK "), "{}", String::from_utf8_lossy(&line));
    mine.write_all(b"BEGIN\r\n").unwrap();

    assert_eq!(ping(&mut mine, 1, None), Some(42), "a plain call is answered");
    ping(&mut mine, 2, Some((200, 7))); // the field the library does not know; answered or not
    assert_eq!(
        ping(&mut mine, 3, None),
        Some(42),
        "a call after one that carried an unknown header field is answered"
    );

    drop(mine);
    server.join().unwrap();
}
