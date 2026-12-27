use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

/// The ports of the tests' own servers on the loopback, which the internet check lets in.
static LISTED: Mutex<Vec<u16>> = Mutex::new(Vec::new());

fn listed(addr: &SocketAddr) -> bool {
    addr.ip().is_loopback() && LISTED.lock().unwrap().contains(&addr.port())
}

/// What a test server answers a path with.
#[derive(Clone)]
enum Reply {
    Page { content_type: &'static str, body: Vec<u8> },
    Redirect(String),
    /// Headers at once, then a byte every 200 ms.
    Drip,
}

struct Server {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// A server the internet check lets in.
    fn listed(routes: Vec<(&str, Reply)>) -> Server {
        let server = Server::unlisted(routes);
        LISTED.lock().unwrap().push(server.port);
        server
    }

    /// A server that stands for the machine's own services: never listed.
    fn unlisted(routes: Vec<(&str, Reply)>) -> Server {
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
                        let (routes, seen) = (routes.clone(), seen.clone());
                        std::thread::spawn(move || serve(stream, &routes, &seen));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Server { port, requests, stop }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The system hands a freed port to whoever binds next: take it off the list.
        LISTED.lock().unwrap().retain(|port| *port != self.port);
    }
}

fn serve(mut stream: TcpStream, routes: &HashMap<String, Reply>, seen: &Mutex<Vec<String>>) {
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
    let target = line.split(' ').nth(1).unwrap_or("/").to_string();
    seen.lock().unwrap().push(target.clone());
    let path = target.split('?').next().unwrap_or("/");
    let wire = match routes.get(path) {
        Some(Reply::Page { content_type, body }) => {
            let mut wire = format!("HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
            wire.extend_from_slice(body);
            wire
        }
        Some(Reply::Redirect(to)) => format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
        Some(Reply::Drip) => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n");
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(200));
                if stream.write_all(b"x").and_then(|_| stream.flush()).is_err() {
                    return;
                }
            }
            return;
        }
        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
    };
    let _ = stream.write_all(&wire);
}

fn html(body: &str) -> Reply {
    Reply::Page { content_type: "text/html; charset=utf-8", body: body.as_bytes().to_vec() }
}

/// Options that reach the tests' listed servers over plain `http` (nothing here speaks TLS).
fn local(redirects: usize) -> Options {
    Options { timeout: Some(Duration::from_secs(5)), redirects, plain_http: true, also_allow: Some(listed) }
}

fn read(url: &str, options: &Options) -> Result<String, String> {
    page_with(url, options, PAGE_MOST_BYTES)
}

#[test]
fn a_redirect_to_the_loopback_a_private_or_a_link_local_address_is_refused_and_never_connected_to() {
    let secret = Server::unlisted(vec![("/history", html("SECRET-LOCAL-SERVICE-BODY"))]);
    let front = Server::listed(vec![
        ("/loopback", Reply::Redirect(secret.url("/history"))),
        ("/private", Reply::Redirect("http://10.0.0.5/admin".to_string())),
        ("/link-local", Reply::Redirect("http://169.254.169.254/latest/meta-data".to_string())),
        ("/v6", Reply::Redirect("http://[::1]/".to_string())),
    ]);
    for path in ["/loopback", "/private", "/link-local", "/v6"] {
        let refused = read(&front.url(path), &local(5)).unwrap_err();
        assert!(refused.contains("on this machine or a private network"), "{path}: {refused}");
    }
    assert!(secret.requests().is_empty(), "the unlisted server was connected to");
    assert_eq!(front.requests().len(), 4);
}

#[test]
fn a_redirect_to_http_is_refused_and_so_is_one_that_leaves_the_schemes_a_fetch_takes() {
    let base = url::Url::parse("https://example.com/a").unwrap();
    let https_only = Options::new(Duration::from_secs(5), 5);
    for (location, expected) in [
        ("http://example.com/b", "only https"),
        ("ftp://example.com/b", "only https"),
        ("file:///etc/passwd", "only https"),
        ("https://user:pw@example.com/b", "user name or password"),
    ] {
        let refused = next_hop(&base, location, &https_only).unwrap_err();
        assert!(refused.contains(expected), "{location}: {refused}");
        assert!(!refused.contains("pw"), "{refused}");
    }
    assert_eq!(next_hop(&base, "/b?x=1&y=2;z", &https_only).unwrap().as_str(), "https://example.com/b?x=1&y=2;z");
    assert_eq!(next_hop(&base, "https://other.example/c", &https_only).unwrap().host_str(), Some("other.example"));
    // Nothing is connected to for a first address that is `http`, either.
    let front = Server::listed(vec![("/", html("hello"))]);
    let refused = read(&front.url("/"), &Options { plain_http: false, ..local(5) }).unwrap_err();
    assert!(refused.contains("only https"), "{refused}");
    assert!(front.requests().is_empty());
}

#[test]
fn the_sixth_redirect_is_refused_and_the_fifth_is_followed() {
    let mut routes: Vec<(String, Reply)> = (0..6).map(|n| (format!("/r{n}"), Reply::Redirect(format!("/r{}", n + 1)))).collect();
    routes.push(("/r6".to_string(), html("the end")));
    let server = Server::listed(routes.iter().map(|(path, reply)| (path.as_str(), reply.clone())).collect());
    // r1 is the first redirect's target; starting at r1 takes five hops to r6.
    assert_eq!(read(&server.url("/r1"), &local(5)).unwrap(), "the end");
    let refused = read(&server.url("/r0"), &local(5)).unwrap_err();
    assert!(refused.contains("more than 5 redirects"), "{refused}");
    let none = read(&server.url("/r5"), &local(0)).unwrap_err();
    assert!(none.contains("does not follow redirects"), "{none}");
}

#[test]
fn a_name_with_one_private_address_among_public_ones_is_refused() {
    let public: SocketAddr = "93.184.216.34:443".parse().unwrap();
    let private: SocketAddr = "10.1.2.3:443".parse().unwrap();
    assert_eq!(checked(vec![public], None).unwrap(), vec![public]);
    assert_eq!(checked(vec![public, "8.8.8.8:443".parse().unwrap()], None).unwrap().len(), 2);
    assert!(checked(vec![public, private], None).is_err());
    assert!(checked(vec![private, public], None).is_err());
    assert!(checked(vec![], None).is_err());

    fn mixed(_: &str) -> io::Result<Vec<SocketAddr>> {
        Ok(vec!["93.184.216.34:443".parse().unwrap(), "169.254.169.254:443".parse().unwrap()])
    }
    let refused = open_with("https://rebinding.example/", &Options::new(Duration::from_secs(5), 5), &[], 0, mixed).unwrap_err();
    assert!(refused.contains("on this machine or a private network"), "{refused}");
}

#[test]
fn an_address_inside_an_ipv6_one_is_judged_by_the_address_inside() {
    for host in [
        "[::ffff:7f00:1]", "[::ffff:10.0.0.1]", "[::ffff:a9fe:a9fe]", "[64:ff9b::7f00:1]", "[64:ff9b::a9fe:a9fe]", "[2002:7f00:1::1]",
        "[2002:a00:1::1]", "[::7f00:1]", "[::1]", "[fe80::1]", "[fd00::1]", "[64:ff9b:1::a00:1]",
    ] {
        let location = format!("https://{host}/");
        let refused = open(&location, &Options::new(Duration::from_secs(5), 5), &[], 0).unwrap_err();
        assert!(refused.contains("on this machine or a private network"), "{host}: {refused}");
        assert!(literal_refusal(&location, &Options::new(Duration::from_secs(5), 5)).is_some(), "{host}");
    }
    assert!(literal_refusal("https://[2606:4700:4700::1111]/", &Options::new(Duration::from_secs(5), 5)).is_none());
    assert!(literal_refusal("https://93.184.216.34/", &Options::new(Duration::from_secs(5), 5)).is_none());
    assert!(literal_refusal("https://localhost/", &Options::new(Duration::from_secs(5), 5)).is_some());
    assert!(literal_refusal("https://example.com/", &Options::new(Duration::from_secs(5), 5)).is_none());
}

#[test]
fn a_body_over_the_cap_is_refused_and_one_at_the_cap_is_taken() {
    let server = Server::listed(vec![("/ten", html("0123456789")), ("/eleven", html("0123456789a"))]);
    assert_eq!(page_with(&server.url("/ten"), &local(0), 10).unwrap(), "0123456789");
    let refused = page_with(&server.url("/eleven"), &local(0), 10).unwrap_err();
    assert!(refused.contains("larger than 10 bytes"), "{refused}");
    assert_eq!(read_capped(std::io::Cursor::new(vec![7u8; 10]), 10).unwrap().len(), 10);
    let mut reader = std::io::Cursor::new(vec![0u8; 1000]);
    assert!(read_capped(&mut reader, 10).is_err());
    assert_eq!(reader.position(), 11, "never read past the cap and one byte");
}

#[test]
fn a_server_that_sends_slowly_is_stopped_at_the_limit_for_the_whole() {
    let server = Server::listed(vec![("/drip", Reply::Drip), ("/hop", Reply::Redirect("/drip".to_string()))]);
    let options = Options { timeout: Some(Duration::from_secs(1)), ..local(5) };
    for path in ["/drip", "/hop"] {
        let started = Instant::now();
        let refused = read(&server.url(path), &options).unwrap_err();
        assert!(refused.contains("longer than 1 s") || refused.contains("stopped sending"), "{path}: {refused}");
        assert!(started.elapsed() < Duration::from_secs(4), "{path} took {:?}", started.elapsed());
    }
}

#[test]
fn an_address_with_an_ampersand_and_a_semicolon_is_fetched_as_written() {
    let server = Server::listed(vec![("/search", html("found"))]);
    assert_eq!(read(&server.url("/search?q=salt&pepper=1;x=2&z=%26"), &local(0)).unwrap(), "found");
    assert_eq!(server.requests(), vec!["/search?q=salt&pepper=1;x=2&z=%26".to_string()]);
    let validated = parse("https://example.com/a;b?c=d&e=f", &Options::new(Duration::from_secs(5), 5)).unwrap();
    assert_eq!(validated.as_str(), "https://example.com/a;b?c=d&e=f");
}

#[test]
fn a_page_in_windows_1252_is_read_by_the_charset_the_server_or_the_page_names() {
    let cafe = b"caf\xe9 \x93quoted\x94".to_vec();
    let mut with_meta = b"<html><head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1252\"></head><body>".to_vec();
    with_meta.extend_from_slice(&cafe);
    let server = Server::listed(vec![
        ("/header", Reply::Page { content_type: "text/html; charset=windows-1252", body: cafe.clone() }),
        ("/meta", Reply::Page { content_type: "text/html", body: with_meta }),
        ("/short", Reply::Page { content_type: "text/html", body: [b"<meta charset=iso-8859-1>".as_slice(), b"caf\xe9"].concat() }),
        ("/broken", Reply::Page { content_type: "text/html", body: b"ok \xff\xfe end".to_vec() }),
        ("/plain", Reply::Page { content_type: "text/plain", body: "naïve ✓".as_bytes().to_vec() }),
    ]);
    assert_eq!(read(&server.url("/header"), &local(0)).unwrap(), "café “quoted”");
    assert!(read(&server.url("/meta"), &local(0)).unwrap().ends_with("café “quoted”"));
    assert!(read(&server.url("/short"), &local(0)).unwrap().ends_with("café"));
    // A charset nobody names, and bytes that are not UTF-8: replacement characters, not an error.
    assert_eq!(read(&server.url("/broken"), &local(0)).unwrap(), "ok \u{fffd}\u{fffd} end");
    assert_eq!(read(&server.url("/plain"), &local(0)).unwrap(), "naïve ✓");
}

#[test]
fn an_address_with_a_user_name_is_refused_and_an_error_never_shows_one() {
    let options = Options::new(Duration::from_secs(5), 5);
    for location in ["https://admin:hunter2@example.com/", "https://admin@example.com/", "https://:hunter2@example.com/"] {
        let refused = parse(location, &options).unwrap_err();
        assert!(refused.contains("user name or password"), "{location}: {refused}");
        assert!(!refused.contains("hunter2") && !refused.contains("admin"), "{refused}");
        assert!(open(location, &options, &[], 0).is_err());
    }
    // The text of a failed fetch has the host, and none of the path, query or sign-in.
    let refused = open("https://localhost/private/path?token=SECRET", &options, &[], 0).unwrap_err();
    assert!(refused.contains("localhost") && !refused.contains("SECRET") && !refused.contains("private/path"), "{refused}");
    let refused = open("https://no-such-name.invalid/x?token=SECRET", &options, &[], 0).unwrap_err();
    assert!(!refused.contains("SECRET") && !refused.contains("/x"), "{refused}");
    // Only https: `http`, and the schemes that are not the web at all.
    for location in ["http://example.com/", "ftp://example.com/", "file:///etc/passwd", "not an address"] {
        assert!(parse(location, &options).is_err(), "{location}");
    }
}

#[test]
fn only_a_page_is_read_as_one() {
    let server = Server::listed(vec![
        ("/image", Reply::Page { content_type: "image/png", body: vec![0x89, b'P', b'N', b'G'] }),
        ("/json", Reply::Page { content_type: "application/json", body: b"{}".to_vec() }),
        ("/xhtml", Reply::Page { content_type: "Application/XHTML+xml; charset=utf-8", body: b"<p>x</p>".to_vec() }),
    ]);
    assert!(read(&server.url("/image"), &local(0)).unwrap_err().contains("image/png"));
    assert!(read(&server.url("/json"), &local(0)).unwrap_err().contains("application/json"));
    assert_eq!(read(&server.url("/xhtml"), &local(0)).unwrap(), "<p>x</p>");
    assert_eq!(read(&server.url("/missing"), &local(0)).unwrap_err(), "server said HTTP 404");
}
