//! A refusal sent before the request is all read (#1462): the caller, still sending, reads it.

use std::io::{Read, Write};
use std::time::Duration;

use crate::server::bind;

#[test]
fn a_refusal_waits_for_a_request_that_is_late_and_is_still_read() {
    let listener = bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (g, _, _, _) = super::tests::gateway(false);
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        g.handle(stream);
    });
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    // Too large by its own Content-Length: refused (413) as soon as the head is read.
    write!(s, "POST /v1/chat/completions HTTP/1.1\r\nContent-Length: {}\r\n\r\n", crate::http::MAX_BODY + 1).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    // The body, late: the gateway has decided. This send must not hit a closed socket.
    s.write_all(&vec![b'x'; 600_000]).unwrap();
    let mut got = Vec::new();
    s.read_to_end(&mut got).unwrap();
    assert!(String::from_utf8_lossy(&got).starts_with("HTTP/1.1 413"), "{:?}", String::from_utf8_lossy(&got));
    served.join().unwrap();
}
