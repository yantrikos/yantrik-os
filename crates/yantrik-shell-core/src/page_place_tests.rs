use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

fn fresh_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("page_place_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn allow() -> MayServe {
    Arc::new(|_| Ok(()))
}

struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

fn send(port: u16, raw: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    let cut = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or_else(|| panic!("no head in {:?}", String::from_utf8_lossy(&all)));
    let head = String::from_utf8_lossy(&all[..cut]).to_string();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    Reply { status, head, body: all[cut + 4..].to_vec() }
}

fn get_path(port: u16, path: &str) -> Reply {
    send(port, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"))
}

/// A place showing `page` in a fresh folder holding `files`, and the url of it.
fn shown(files: &[(&str, &str)], page: &str) -> (PagePlace, PathBuf, String, u16) {
    let dir = fresh_dir();
    for (name, body) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let place = PagePlace::new();
    let url = place.show(&dir, page, allow()).unwrap();
    let port = place.port().expect("listening once a page is shown");
    (place, dir, url, port)
}

fn base(url: &str) -> String {
    url.rsplit_once('/').unwrap().0.to_string()
}

fn path_of(url: &str) -> String {
    url.strip_prefix("http://127.0.0.1:").unwrap().split_once('/').map(|(_, p)| format!("/{p}")).unwrap()
}

#[test]
fn nothing_listens_until_a_page_is_shown_and_then_only_on_127_0_0_1() {
    let place = PagePlace::new();
    assert_eq!(place.port(), None);
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let url = place.show(&dir, "a.html", allow()).unwrap();
    let port = place.port().unwrap();
    assert!(url.starts_with(&format!("http://127.0.0.1:{port}/")), "{url}");
    let token = url.trim_start_matches(&format!("http://127.0.0.1:{port}/")).split('/').next().unwrap().to_string();
    assert_eq!(token.len(), 32);
    assert!(token.chars().all(|c| c.is_ascii_hexdigit()));
    assert!(url.ends_with("/a.html"));
    let again = place.show(&dir, "a.html", allow()).unwrap();
    assert_ne!(url, again, "one random address for each show");
    assert_eq!(place.port(), Some(port), "one listener");
}

#[test]
fn a_page_and_what_is_beside_it_are_served_with_the_safe_headers() {
    let (_p, _d, url, port) = shown(&[("index.html", "<h1>hi</h1>"), ("style.css", "a{}"), ("img/logo.png", "PNG")], "index.html");
    let page = get_path(port, &path_of(&url));
    assert_eq!(page.status, 200);
    assert_eq!(page.body, b"<h1>hi</h1>");
    assert_eq!(page.header("content-type").unwrap().split(';').next().unwrap(), "text/html");
    for (name, value) in [
        ("Content-Security-Policy", "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'self'; frame-src 'self'; form-action 'none'; base-uri 'none'; sandbox allow-scripts allow-forms"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        ("Cross-Origin-Resource-Policy", "cross-origin"),
        ("X-DNS-Prefetch-Control", "off"),
        ("Cache-Control", "no-store"),
    ] {
        assert_eq!(page.header(name).as_deref(), Some(value), "{name}");
    }
    let dir_url = base(&path_of(&url));
    assert_eq!(get_path(port, &format!("{dir_url}/style.css")).body, b"a{}");
    let logo = get_path(port, &format!("{dir_url}/img/logo.png"));
    assert_eq!((logo.status, logo.body.as_slice()), (200, b"PNG".as_slice()));
    assert!(logo.header("content-security-policy").is_some(), "every answer, a picture too");
}

#[test]
fn an_unknown_type_is_a_download_and_a_missing_file_is_a_404_with_the_headers() {
    let (_p, _d, url, port) = shown(&[("index.html", "x"), ("data.zzz", "?")], "index.html");
    let dir_url = base(&path_of(&url));
    assert_eq!(get_path(port, &format!("{dir_url}/data.zzz")).header("content-type").as_deref(), Some("application/octet-stream"));
    let missing = get_path(port, &format!("{dir_url}/nothing.png"));
    assert_eq!(missing.status, 404);
    assert!(missing.header("x-content-type-options").is_some());
}

#[test]
fn head_has_the_head_and_no_body_and_only_get_and_head_are_answered() {
    let (_p, _d, url, port) = shown(&[("index.html", "<h1>hi</h1>")], "index.html");
    let path = path_of(&url);
    let head = send(port, &format!("HEAD {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    assert_eq!(head.header("content-length").as_deref(), Some("11"));
    for method in ["POST", "PUT", "DELETE", "OPTIONS", "PATCH"] {
        let r = send(port, &format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\n\r\n"));
        assert_eq!(r.status, 405, "{method}");
        assert!(r.body.len() < 200 && !String::from_utf8_lossy(&r.body).contains("<h1>"));
    }
}

#[test]
fn only_the_host_127_0_0_1_and_its_port_gets_an_answer() {
    let (_p, _d, url, port) = shown(&[("index.html", "secret")], "index.html");
    let path = path_of(&url);
    for host in [format!("localhost:{port}"), format!("evil.example:{port}"), "127.0.0.1".to_string(), format!("127.0.0.1:{}", port.wrapping_add(1)), format!("127.0.0.1.evil.example:{port}"), String::new()] {
        let r = send(port, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n"));
        assert!(r.status >= 400 && !String::from_utf8_lossy(&r.body).contains("secret"), "host {host:?} got {}", r.status);
    }
    let none = send(port, &format!("GET {path} HTTP/1.0\r\n\r\n"));
    assert!(none.status >= 400, "no Host header");
}

#[test]
fn nothing_leaves_the_folder_by_dots_hidden_names_links_or_second_names() {
    let outside = fresh_dir();
    std::fs::write(outside.join("secret.txt"), "TOP SECRET").unwrap();
    let (_p, dir, url, port) = shown(&[("index.html", "x"), (".hidden.png", "H"), (".git/config", "G"), ("sub/ok.png", "ok"), ("exe.png", "E"), ("run.sh", "#!/bin/sh"), ("twin.png", "T")], "index.html");
    symlink(outside.join("secret.txt"), dir.join("out.txt")).unwrap();
    symlink(&outside, dir.join("outdir")).unwrap();
    symlink(dir.join("sub/ok.png"), dir.join("inside.png")).unwrap();
    std::fs::set_permissions(dir.join("exe.png"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::hard_link(dir.join("twin.png"), dir.join("twin2.png")).unwrap();
    let d = base(&path_of(&url));
    let refused = |p: &str| {
        let r = get_path(port, &format!("{d}/{p}"));
        assert!(r.status >= 400, "{p} got {}", r.status);
        let body = String::from_utf8_lossy(&r.body).to_string();
        assert!(!body.contains("TOP SECRET") && body != "H" && body != "G" && body != "E" && body != "T", "{p} leaked {body}");
    };
    for p in ["../secret.txt", "%2e%2e/secret.txt", "sub/../../x", ".hidden.png", ".git/config", "%2ehidden.png", "out.txt", "outdir/secret.txt", "exe.png", "run.sh", "twin.png", "twin2.png", "sub", "sub/", "", "a%00.png", "sub//ok.png/../../../etc/passwd"] {
        refused(p);
    }
    assert_eq!(get_path(port, &format!("{d}/inside.png")).status, 200, "a link that stays inside the folder is a file of it");
    assert_eq!(get_path(port, &format!("{d}/sub/ok.png")).status, 200);
}

#[test]
fn another_folder_or_a_wrong_token_is_not_found() {
    let (_p, _d, url, port) = shown(&[("index.html", "x")], "index.html");
    let file = url.rsplit('/').next().unwrap();
    assert_eq!(get_path(port, &format!("/{}/{file}", "0".repeat(32))).status, 404);
    assert_eq!(get_path(port, &format!("/{file}")).status, 404);
    assert_eq!(get_path(port, "/").status, 404);
    assert_eq!(get_path(port, "/*").status, 404);
}

#[test]
fn a_file_over_64_mb_is_413() {
    let (_p, dir, url, port) = shown(&[("index.html", "x")], "index.html");
    let big = std::fs::File::create(dir.join("big.mp4")).unwrap();
    big.set_len(64 * 1024 * 1024 + 1).unwrap();
    let ok = std::fs::File::create(dir.join("edge.mp4")).unwrap();
    ok.set_len(64 * 1024 * 1024).unwrap();
    let d = base(&path_of(&url));
    assert_eq!(get_path(port, &format!("{d}/big.mp4")).status, 413);
    let edge = send(port, &format!("HEAD {d}/edge.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"));
    assert_eq!(edge.status, 200, "exactly 64 MB is served");
}

#[test]
fn the_callers_own_rule_is_asked_for_every_file_and_a_no_is_a_403() {
    let dir = fresh_dir();
    std::fs::write(dir.join("index.html"), "x").unwrap();
    std::fs::write(dir.join("private.png"), "P").unwrap();
    let place = PagePlace::new();
    let may: MayServe = Arc::new(|p: &Path| if p.ends_with("private.png") { Err("protected".into()) } else { Ok(()) });
    let url = place.show(&dir, "index.html", may).unwrap();
    let port = place.port().unwrap();
    let d = base(&path_of(&url));
    assert_eq!(get_path(port, &format!("{d}/index.html")).status, 200);
    let r = get_path(port, &format!("{d}/private.png"));
    assert_eq!(r.status, 403);
    assert!(r.body != b"P");
}

#[test]
fn the_page_itself_is_checked_when_it_is_shown() {
    let dir = fresh_dir();
    let place = PagePlace::new();
    assert!(place.show(&dir, "missing.html", allow()).is_err());
    assert!(place.show(&dir, "../x.html", allow()).is_err());
    assert!(place.show(&dir, ".hidden.html", allow()).is_err());
    assert!(place.show(&dir, "a/b.html", allow()).is_err(), "a name, not a path");
    std::fs::write(dir.join("run.sh"), "x").unwrap();
    assert!(place.show(&dir, "run.sh", allow()).is_err(), "what runs is not shown");
    assert_eq!(place.port(), None, "no listener for a show that was refused");
}

#[test]
fn sixteen_pages_are_kept_and_the_oldest_goes() {
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let place = PagePlace::new();
    let urls: Vec<String> = (0..17).map(|_| place.show(&dir, "a.html", allow()).unwrap()).collect();
    let port = place.port().unwrap();
    assert_eq!(get_path(port, &path_of(&urls[0])).status, 404, "the oldest is gone");
    for u in &urls[1..] {
        assert_eq!(get_path(port, &path_of(u)).status, 200);
    }
}

#[test]
fn a_head_of_more_than_8_kb_is_refused() {
    let (_p, _d, url, port) = shown(&[("index.html", "x")], "index.html");
    let long = "a".repeat(9000);
    let r = send(port, &format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Pad: {long}\r\n\r\n", path_of(&url)));
    assert_eq!(r.status, 431);
}

#[test]
fn a_head_that_does_not_come_is_dropped_and_eight_at_once_is_the_limit() {
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let place = PagePlace::with_head_time(Duration::from_millis(400));
    let url = place.show(&dir, "a.html", allow()).unwrap();
    let port = place.port().unwrap();
    let idle: Vec<TcpStream> = (0..8).map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(100));
    let ninth = send(port, &format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n", path_of(&url)));
    assert_eq!(ninth.status, 503, "a ninth at once is turned away");
    std::thread::sleep(Duration::from_millis(900));
    let mut slow = idle;
    let mut buf = [0u8; 64];
    slow[0].set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let n = slow[0].read(&mut buf).unwrap_or(0);
    assert!(n == 0 || String::from_utf8_lossy(&buf[..n]).contains(" 408"), "a head that never comes ends the connection");
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "and the places are free again");
}

fn me() -> u32 {
    unsafe { libc::getuid() }
}

/// What a connection gets when it is let go with no answer: nothing at all.
fn silence(port: u16, path: &str) -> usize {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let _ = s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes());
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    all.len()
}

fn big_file(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), vec![7u8; 64 << 20]).unwrap();
}

#[test]
fn only_a_page_is_shown_and_a_pdf_does_not_put_the_folder_behind_an_address() {
    let dir = fresh_dir();
    for name in ["bill.pdf", "pic.png", "notes.txt", "song.mp3", "data.json", "page.xml"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    std::fs::write(dir.join("tax.txt"), "secret").unwrap();
    let place = PagePlace::new();
    for name in ["bill.pdf", "pic.png", "notes.txt", "song.mp3", "data.json", "page.xml"] {
        assert!(place.show(&dir, name, allow()).is_err(), "{name} is not a page");
    }
    assert_eq!(place.port(), None, "no listener, no address, for a file that is not a page");
    for name in ["a.html", "b.HTM", "c.svg"] {
        std::fs::write(dir.join(name), "x").unwrap();
        assert!(place.show(&dir, name, allow()).is_ok(), "{name}");
    }
}

#[test]
fn a_named_pipe_in_the_folder_does_not_stop_the_server() {
    let dir = fresh_dir();
    std::fs::write(dir.join("index.html"), "x").unwrap();
    let fifo = std::ffi::CString::new(dir.join("pipe").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
    let place = PagePlace::new();
    let url = place.show(&dir, "index.html", allow()).unwrap();
    let port = place.port().unwrap();
    let d = base(&path_of(&url));
    let started = Instant::now();
    let askers: Vec<_> = (0..8).map(|_| { let d = d.clone(); std::thread::spawn(move || send(port, &format!("GET {d}/pipe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n")).status) }).collect();
    for a in askers {
        assert_eq!(a.join().expect("the pipe is answered"), 404, "not a regular file");
    }
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "and the page itself still gets its answer");
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn showing_a_pipe_as_the_page_is_refused_at_once_and_does_not_wait_for_a_writer() {
    let dir = fresh_dir();
    let fifo = std::ffi::CString::new(dir.join("pipe.html").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
    let (tx, rx) = std::sync::mpsc::channel();
    let folder = dir.clone();
    std::thread::spawn(move || drop(tx.send(PagePlace::new().show(&folder, "pipe.html", allow()))));
    let said = rx.recv_timeout(Duration::from_secs(3)).expect("the show does not wait on a pipe");
    assert!(said.is_err());
}

#[test]
fn the_place_among_the_eight_is_given_back_also_after_a_panic() {
    let dir = fresh_dir();
    std::fs::write(dir.join("index.html"), "x").unwrap();
    std::fs::write(dir.join("boom.png"), "x").unwrap();
    let place = PagePlace::new();
    let may: MayServe = Arc::new(|p: &Path| if p.ends_with("boom.png") { panic!("the caller's rule fell over") } else { Ok(()) });
    let url = place.show(&dir, "index.html", may).unwrap();
    let port = place.port().unwrap();
    let d = base(&path_of(&url));
    for _ in 0..10 {
        silence(port, &format!("{d}/boom.png"));
    }
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "ten panics did not use up the eight places");
}

#[test]
fn only_a_connection_of_the_same_account_is_answered() {
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    for (name, owner) in [("another account", (|_, _| Some(unsafe { libc::getuid() } + 1)) as OwnerOf), ("an owner that cannot be found", |_, _| None)] {
        let place = PagePlace::new().with_owner(owner);
        let url = place.show(&dir, "a.html", allow()).unwrap();
        assert_eq!(silence(place.port().unwrap(), &path_of(&url)), 0, "{name}: no answer, not even a refusal");
    }
    let same = PagePlace::new().with_owner(|_, _| Some(unsafe { libc::getuid() }));
    let url = same.show(&dir, "a.html", allow()).unwrap();
    assert_eq!(get_path(same.port().unwrap(), &path_of(&url)).status, 200);
}

#[test]
fn the_real_lookup_finds_this_account_on_this_machine() {
    let (_p, _d, url, port) = shown(&[("a.html", "x")], "a.html");
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "a connection of ours is answered by the kernel's own table");
    let _ = me();
}

#[test]
fn eight_readers_that_take_nothing_do_not_hold_the_place() {
    let dir = fresh_dir();
    std::fs::write(dir.join("index.html"), "x").unwrap();
    big_file(&dir, "big.mp4");
    let place = PagePlace::with_limits(Limits { head: Duration::from_secs(10), stall: Duration::from_millis(300), total: Duration::from_secs(60) });
    let url = place.show(&dir, "index.html", allow()).unwrap();
    let port = place.port().unwrap();
    let d = base(&path_of(&url));
    let mut held = Vec::new();
    for _ in 0..8 {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("GET {d}/big.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes()).unwrap();
        held.push(s);
    }
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "a write that makes no progress ends, and the page is answered");
    drop(held);
}

#[test]
fn one_connection_may_take_only_so_long_in_all() {
    let dir = fresh_dir();
    std::fs::write(dir.join("index.html"), "x").unwrap();
    big_file(&dir, "big.mp4");
    let place = PagePlace::with_limits(Limits { head: Duration::from_secs(10), stall: Duration::from_secs(5), total: Duration::from_millis(600) });
    let url = place.show(&dir, "index.html", allow()).unwrap();
    let port = place.port().unwrap();
    let d = base(&path_of(&url));
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(format!("GET {d}/big.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes()).unwrap();
    let mut chunk = vec![0u8; 64 * 1024];
    let mut got = 0usize;
    let slow_until = Instant::now() + Duration::from_millis(1400);
    while Instant::now() < slow_until {
        got += s.read(&mut chunk).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(40));
    }
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    loop {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    assert!(got < 64 << 20, "the connection was ended after its time, with {got} of 67108864 bytes read");
}

#[test]
fn nothing_is_answered_while_private_mode_or_the_lock_shuts_the_place() {
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let place = PagePlace::new();
    let url = place.show(&dir, "a.html", allow()).unwrap();
    let port = place.port().unwrap();
    let shut = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = shut.clone();
    place.shut_when(Arc::new(move || flag.load(Ordering::SeqCst)));
    assert_eq!(get_path(port, &path_of(&url)).status, 200);
    shut.store(true, Ordering::SeqCst);
    assert_eq!(silence(port, &path_of(&url)), 0, "shut: no answer at all");
    shut.store(false, Ordering::SeqCst);
    assert_eq!(get_path(port, &path_of(&url)).status, 200, "and it goes on after");
    // A connection that was open before it was shut gets nothing either.
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(format!("GET {} HTTP/1.1\r\n", path_of(&url)).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    shut.store(true, Ordering::SeqCst);
    s.write_all(format!("Host: 127.0.0.1:{port}\r\n\r\n").as_bytes()).unwrap();
    let mut got = Vec::new();
    let _ = s.read_to_end(&mut got);
    assert!(got.is_empty(), "{:?}", String::from_utf8_lossy(&got));
}

#[test]
fn a_rule_that_panics_while_a_page_is_shown_is_not_told_as_slow() {
    let dir = fresh_dir();
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let why = PagePlace::new().show(&dir, "a.html", Arc::new(|_| panic!("the rule"))).unwrap_err();
    assert!(why.contains("could not be checked") && why.contains("nothing was opened"), "{why}");
}

#[test]
fn a_name_with_an_invisible_character_or_a_percent_dot_is_not_shown_or_served() {
    let dir = fresh_dir();
    let place = PagePlace::new();
    for name in ["a%2e.html", "a%2E.html", "a\u{200b}.html", "a\u{202e}lmth.x", "a\u{7}.html"] {
        std::fs::write(dir.join(name), "x").unwrap();
        assert!(place.show(&dir, name, allow()).is_err(), "{name:?}");
    }
}
