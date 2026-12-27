//! A test server on the loopback and the options that let a fetch reach it, for this crate's tests
//! and for the tests of those who fetch through it (feature `test-support`: never in a product).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::Options;

/// The ports of the tests' own servers on the loopback, which the internet check lets in.
static LISTED: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// The internet check's `also_allow` for the tests: only a [`Server::listed`] port.
pub fn listed(addr: &SocketAddr) -> bool {
    addr.ip().is_loopback() && LISTED.lock().unwrap().contains(&addr.port())
}

/// What a test server answers a path with.
#[derive(Clone)]
pub enum Reply {
    Page { content_type: &'static str, body: Vec<u8> },
    Redirect(String),
    /// A body that does not say how long it is: it ends when the connection does.
    Unsized { body: Vec<u8> },
    /// A body sent in chunks, to the last one: whole, though the response never says how long it is.
    Chunked { body: Vec<u8> },
    /// A body that breaks off: the server promises 1,024 bytes (as one chunk, or by `Content-Length`)
    /// and sends only `sent`, then closes the connection.
    Broken { chunked: bool, sent: Vec<u8> },
    /// A 206 with a part of a file, though none was asked for.
    Part { body: Vec<u8>, of: u64 },
    /// Headers at once, then nothing, until the server is dropped: a response that never finishes.
    Stall,
}

pub struct Server {
    port: u16,
    requests: Arc<Seen>,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// A server the internet check lets in.
    pub fn listed(routes: Vec<(&str, Reply)>) -> Server {
        let server = Server::unlisted(routes);
        LISTED.lock().unwrap().push(server.port);
        server
    }

    /// A server that stands for the machine's own services: never listed.
    pub fn unlisted(routes: Vec<(&str, Reply)>) -> Server {
        let routes: HashMap<String, Reply> = routes.into_iter().map(|(path, reply)| (path.to_string(), reply)).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, done) = (requests.clone(), stop.clone());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (routes, seen, done) = (routes.clone(), seen.clone(), done.clone());
                        std::thread::spawn(move || serve(stream, &routes, &seen, &done));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Server { port, requests, stop }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// The request targets (path and query) the server has been asked for, and the methods with them.
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|(_, target, _)| target.clone()).collect()
    }

    /// The heads (request line and headers) of the requests, in order.
    pub fn heads(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|(_, _, head)| head.clone()).collect()
    }

    /// The methods of the requests, in order.
    pub fn methods(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|(method, _, _)| method.clone()).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The system hands a freed port to whoever binds next: take it off the list.
        LISTED.lock().unwrap().retain(|port| *port != self.port);
    }
}

/// Method, target and the whole head of each request.
type Seen = Mutex<Vec<(String, String, String)>>;

fn serve(mut stream: TcpStream, routes: &HashMap<String, Reply>, seen: &Seen, stop: &AtomicBool) {
    stream.set_nonblocking(false).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        head.push(byte[0]);
    }
    let line = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
    let method = line.split(' ').next().unwrap_or_default().to_string();
    let target = line.split(' ').nth(1).unwrap_or("/").to_string();
    seen.lock().unwrap().push((method.clone(), target.clone(), String::from_utf8_lossy(&head).into_owned()));
    let path = target.split('?').next().unwrap_or("/");
    let wire = match routes.get(path) {
        Some(Reply::Page { content_type, body }) => {
            let mut wire = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
            if method != "HEAD" {
                wire.extend_from_slice(body);
            }
            wire
        }
        Some(Reply::Part { body, of }) => {
            let mut wire = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes 0-{}/{of}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len().saturating_sub(1),
                body.len()
            )
            .into_bytes();
            wire.extend_from_slice(body);
            wire
        }
        Some(Reply::Unsized { body }) => {
            let mut wire = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n".to_vec();
            wire.extend_from_slice(body);
            wire
        }
        Some(Reply::Chunked { body }) => {
            let mut wire = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
            wire.extend_from_slice(format!("{:x}\r\n", body.len()).as_bytes());
            wire.extend_from_slice(body);
            wire.extend_from_slice(b"\r\n0\r\n\r\n");
            wire
        }
        Some(Reply::Redirect(to)) => format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
        Some(Reply::Broken { chunked, sent }) => {
            let mut wire = if *chunked {
                b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n400\r\n".to_vec()
            } else {
                b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n".to_vec()
            };
            wire.extend_from_slice(sent);
            wire
        }
        Some(Reply::Stall) => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n");
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            }
            return;
        }
        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
    };
    let _ = stream.write_all(&wire);
}

pub fn html(body: &str) -> Reply {
    Reply::Page { content_type: "text/html; charset=utf-8", body: body.as_bytes().to_vec() }
}

/// Options that reach the tests' listed servers over plain `http` (nothing here speaks TLS).
pub fn local(redirects: usize) -> Options {
    Options { timeout: Some(Duration::from_secs(5)), redirects, plain_http: true, also_allow: Some(listed) }
}
