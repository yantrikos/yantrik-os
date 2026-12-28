use std::net::SocketAddr;
use std::time::{Duration, Instant};

use super::*;
use crate::testing::{html, local, Reply, Server};

fn read(url: &str, options: &Options) -> Result<String, String> {
    page_with(url, options, PAGE_MOST_BYTES).map(|page| page.text)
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
fn a_page_over_the_cap_is_cut_and_says_so_and_anything_else_over_it_is_refused() {
    let server = Server::listed(vec![
        ("/ten", html("0123456789")),
        ("/eleven", html("0123456789a")),
        ("/plain", Reply::Page { content_type: "text/plain", body: b"0123456789a".to_vec() }),
        ("/json", Reply::Page { content_type: "application/json", body: b"[0,1,2,3,4,5,6,7,8,9,10]".to_vec() }),
        ("/image", Reply::Page { content_type: "image/png", body: vec![0u8; 11] }),
    ]);
    let ten = page_with(&server.url("/ten"), &local(0), 10).unwrap();
    assert_eq!((ten.text.as_str(), ten.cut), ("0123456789", false));
    let cut = page_with(&server.url("/eleven"), &local(0), 10).unwrap();
    assert_eq!((cut.text.as_str(), cut.cut), ("0123456789", true));
    let plain = page_with(&server.url("/plain"), &local(0), 10).unwrap();
    assert_eq!((plain.text.as_str(), plain.cut), ("0123456789", true));
    // What is not a page is whole or nothing: half a JSON document or a picture is no use.
    let json = [PAGE_TYPES.as_slice(), &["application/json"]].concat();
    let refused = body(&server.url("/json"), &local(0), 10, &json).unwrap_err();
    assert!(refused.contains("larger than 10 bytes"), "{refused}");
    assert!(body(&server.url("/image"), &local(0), 10, &[]).unwrap_err().contains("larger than 10 bytes"));
    assert_eq!(body(&server.url("/json"), &local(0), 100, &json).unwrap().bytes.len(), 24);
    let refused = body(&server.url("/json"), &local(0), 100, &PAGE_TYPES).unwrap_err();
    assert!(refused.contains("application/json"), "{refused}");
    assert_eq!(read_capped(std::io::Cursor::new(vec![7u8; 10]), 10).unwrap().len(), 10);
    let mut reader = std::io::Cursor::new(vec![0u8; 1000]);
    assert!(read_capped(&mut reader, 10).is_err());
    assert_eq!(reader.position(), 11, "never read past the cap and one byte");
}

#[test]
fn a_page_of_three_mib_is_cut_at_one_and_a_wide_character_on_the_edge_does_not_spoil_it() {
    let edge = PAGE_MOST_BYTES as usize;
    let mut wide = "<p>".to_string();
    wide.push_str(&"a".repeat(edge - 4)); // 3 + (edge - 4) = edge - 1 bytes: the euro sign starts one byte before the cap
    wide.push('\u{20ac}');
    wide.push_str(&"b".repeat(3 * 1024 * 1024 - edge));
    // The same page in windows-1252 and a two-byte character in UTF-16 would be other cases of the
    // same rule: the decoder holds an unfinished character back instead of making one of it.
    let mut tag = "<p>".to_string();
    tag.push_str(&"a".repeat(edge - 3 - 12));
    tag.push_str("<a href=\"https://example.com/long/address\">more</a>");
    tag.push_str(&"c".repeat(3 * 1024 * 1024 - edge));
    let server = Server::listed(vec![("/wide", html(&wide)), ("/tag", html(&tag))]);
    let options = Options { timeout: Some(Duration::from_secs(20)), ..local(0) };

    let page = page_with(&server.url("/wide"), &options, PAGE_MOST_BYTES).unwrap();
    assert!(page.cut);
    assert!(!page.text.contains('\u{fffd}'), "the half of a character became a replacement character");
    assert_eq!(page.text.len(), edge - 1, "everything up to the unfinished character, and nothing of it");
    assert!(page.text.starts_with("<p>aaa") && page.text.ends_with('a'));

    // A tag cut in the middle is dropped whole: what is left ends with the text before it.
    let page = page_with(&server.url("/tag"), &options, PAGE_MOST_BYTES).unwrap();
    assert!(page.cut);
    assert!(page.text.ends_with('a') && !page.text.contains("<a href"), "{}", &page.text[page.text.len() - 40..]);
    // A page that is not cut keeps what is in it, a lone `<` in the text included.
    let whole = Server::listed(vec![("/whole", html("<p>1 < 2</p>"))]);
    let whole_page = page_with(&whole.url("/whole"), &local(0), 100).unwrap();
    assert_eq!((whole_page.text.as_str(), whole_page.cut), ("<p>1 < 2</p>", false));
}

#[test]
fn a_server_that_never_finishes_is_stopped_at_the_limit_for_the_whole() {
    let server = Server::listed(vec![("/stall", Reply::Stall), ("/hop", Reply::Redirect("/stall".to_string()))]);
    let options = Options { timeout: Some(Duration::from_secs(1)), ..local(5) };
    for path in ["/stall", "/hop"] {
        let started = Instant::now();
        let refused = read(&server.url(path), &options).unwrap_err();
        assert!(refused.contains("longer than 1 s") || refused.contains("stopped sending"), "{path}: {refused}");
        // The server never finishes, so the only way out is the limit; the bound is wide so that a
        // loaded runner that is slow to wake the thread does not fail it.
        assert!(started.elapsed() < Duration::from_secs(30), "{path} took {:?}", started.elapsed());
    }
}

#[test]
fn headers_are_asked_for_once_and_a_redirect_is_shown_not_followed() {
    let secret = Server::unlisted(vec![("/history", html("SECRET"))]);
    let server = Server::listed(vec![
        ("/page", html("hello")),
        ("/away", Reply::Redirect(secret.url("/history"))),
    ]);
    let shown = head(&server.url("/page"), &local(5)).unwrap();
    assert!(shown.starts_with("HTTP/1.1 200 OK\n"), "{shown}");
    assert!(shown.to_ascii_lowercase().contains("content-type: text/html; charset=utf-8"), "{shown}");
    assert_eq!(server.methods(), vec!["HEAD".to_string()]);
    let shown = head(&server.url("/away"), &local(5)).unwrap();
    assert!(shown.starts_with("HTTP/1.1 302 Found\n") && shown.contains(&secret.url("/history")), "{shown}");
    assert!(secret.requests().is_empty(), "a redirect was followed");
    assert!(head("http://127.0.0.1:1/", &Options::new(Duration::from_secs(5), 0)).unwrap_err().contains("only https"));
    assert!(head("https://localhost/", &Options::new(Duration::from_secs(5), 0)).unwrap_err().contains("on this machine"));
    assert_eq!(head(&server.url("/missing"), &local(5)).unwrap().lines().next(), Some("HTTP/1.1 404 Not Found"));
}

/// The files in a directory, by name.
fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-public-fetch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_download_that_fails_leaves_no_file_and_keeps_the_one_that_was_there() {
    let dir = scratch("failed");
    let secret = Server::unlisted(vec![("/history", html("SECRET"))]);
    let server = Server::listed(vec![
        ("/ok", Reply::Page { content_type: "image/png", body: vec![9u8; 100] }),
        ("/big", Reply::Page { content_type: "application/octet-stream", body: vec![1u8; 1000] }),
        ("/unsized", Reply::Unsized { body: vec![2u8; 1000] }),
        ("/stall", Reply::Stall),
        ("/private", Reply::Redirect(secret.url("/history"))),
    ]);
    let target = dir.join("file.bin");
    assert_eq!(download(&server.url("/ok"), &local(5), 1000, &target).unwrap().bytes, 100);
    assert_eq!(std::fs::read(&target).unwrap(), vec![9u8; 100]);
    // Each of these fails on the way; the file that was there is what is there afterwards.
    let short = Options { timeout: Some(Duration::from_secs(1)), ..local(5) };
    for (path, options, most, why) in [("/big", local(5), 500, "larger than 500 bytes"), ("/unsized", local(5), 500, "larger than 500 bytes"), ("/stall", short, 5000, "stopped sending"), ("/missing", local(5), 500, "HTTP 404"), ("/private", local(5), 500, "on this machine")] {
        let refused = download(&server.url(path), &options, most, &target).unwrap_err();
        assert!(refused.contains(why), "{path}: {refused}");
        assert_eq!(files(&dir), vec!["file.bin".to_string()], "{path} left something behind");
        assert_eq!(std::fs::read(&target).unwrap(), vec![9u8; 100], "{path} changed the file");
    }
    assert!(secret.requests().is_empty());
    // And a download that stops half-way: the server promises 1000 bytes and sends none.
    let other = dir.join("new.bin");
    assert!(download(&server.url("/stall"), &Options { timeout: Some(Duration::from_secs(1)), ..local(5) }, 5000, &other).is_err());
    assert_eq!(files(&dir), vec!["file.bin".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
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

fn long_page(start: &str, tail: &str) -> Vec<u8> {
    let mut page = start.as_bytes().to_vec();
    page.resize(PAGE_MOST_BYTES as usize, b'a');
    page.extend_from_slice(tail.as_bytes());
    page
}

#[test]
fn a_less_than_sign_in_the_text_of_a_long_page_costs_nothing_and_a_tag_cut_at_the_end_is_dropped() {
    let html = "text/html; charset=utf-8";
    // A `<` with no `>` after it, far from the cut: it is text ("5 < 6", a script), and all stays.
    for start in ["<p>temperature < 5 degrees ", "<script>if (1 < 2) { x() }", "<p>a <3 b "] {
        let body = long_page(start, "more");
        let text = decode(&body[..PAGE_MOST_BYTES as usize], html, true);
        assert_eq!(text.len(), PAGE_MOST_BYTES as usize, "{start}: the text after the `<` was dropped");
    }
    // A tag that is unfinished at the very end goes, with a letter, `/` or `!` after the `<`.
    for end in ["<a href=\"https://exa", "</di", "<!-- a comm", "<b"] {
        let mut body = long_page("<p>x", "");
        body.truncate(PAGE_MOST_BYTES as usize - end.len());
        body.extend_from_slice(end.as_bytes());
        let text = decode(&body, html, true);
        assert_eq!(text.len(), PAGE_MOST_BYTES as usize - end.len(), "{end}");
        assert!(text.ends_with('a') && !text.contains(end), "{end}");
    }
    // A `<` that is followed by a space, a digit or nothing is text even in the last 4 KB.
    for end in ["x < ", "x <5 ", "x <"] {
        let mut body = long_page("<p>x", "");
        body.truncate(PAGE_MOST_BYTES as usize - end.len());
        body.extend_from_slice(end.as_bytes());
        assert_eq!(decode(&body, html, true).len(), PAGE_MOST_BYTES as usize, "{end}");
    }
    // A tag that began more than 4 KB before the end and never closed is not an unfinished tag.
    let mut body = long_page("<p>x", "");
    body.splice(100..100, b"<div class=\"x".iter().copied());
    body.truncate(PAGE_MOST_BYTES as usize);
    assert_eq!(decode(&body, html, true).len(), PAGE_MOST_BYTES as usize);
}

#[test]
fn a_download_with_a_stated_length_is_whole_when_it_matches_and_an_error_when_it_does_not() {
    let dir = scratch("stated");
    let server = Server::listed(vec![
        ("/whole", Reply::Page { content_type: "application/octet-stream", body: vec![5u8; 1024] }),
        ("/broken", Reply::Broken { chunked: false, sent: vec![7u8; 27] }),
    ]);
    let target = dir.join("file.bin");
    let whole = download(&server.url("/whole"), &local(0), 10_000, &target).unwrap();
    assert_eq!((whole.bytes, whole.complete, whole.path.as_path()), (1024, Complete::Yes, target.as_path()));
    let refused = download(&server.url("/broken"), &local(0), 10_000, &target).unwrap_err();
    assert!(refused.starts_with("the download"), "{refused}");
    assert_eq!(std::fs::read(&target).unwrap(), vec![5u8; 1024], "the good file was replaced");
    assert_eq!(files(&dir), vec!["file.bin".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_without_a_stated_length_is_kept_and_never_called_whole() {
    let dir = scratch("unknown");
    // The three forms the server may take: chunks to the last one, chunks that stop in the middle, and a body
    // that is simply ended by closing. ureq cannot tell the last from the others, so none is whole.
    let server = Server::listed(vec![
        ("/chunked", Reply::Chunked { body: vec![3u8; 1024] }),
        ("/chunked-broken", Reply::Broken { chunked: true, sent: vec![7u8; 27] }),
        ("/closed", Reply::Unsized { body: vec![4u8; 7] }),
    ]);
    for (path, bytes) in [("/chunked", 1024), ("/chunked-broken", 27), ("/closed", 7)] {
        let target = dir.join(format!("{}.zip", path.trim_start_matches('/')));
        let got = download(&server.url(path), &local(0), 10_000, &target).unwrap();
        assert_eq!((got.bytes, got.complete), (bytes, Complete::Unknown), "{path}");
        assert_eq!(got.path, target, "{path}");
        assert_eq!(std::fs::metadata(&target).unwrap().len(), bytes, "{path}");
    }
    assert!(UNKNOWN_LENGTH.starts_with("The server did not say how long this file is, so it cannot be told whether it is complete"));
    // Nothing but the three files, no part file.
    assert_eq!(files(&dir).len(), 3, "{:?}", files(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A part that nobody asked for has a length of its own, and it matches.
#[test]
fn a_part_of_a_file_is_not_the_file() {
    let dir = scratch("part");
    let server = Server::listed(vec![("/a.zip", Reply::Part { body: vec![7u8; 7], of: 9_000 })]);
    let target = dir.join("a.zip");
    std::fs::write(&target, b"the good file").unwrap();
    assert!(download(&server.url("/a.zip"), &local(0), 10_000, &target).unwrap_err().contains("206"));
    assert_eq!(std::fs::read(&target).unwrap(), b"the good file");
    assert_eq!(files(&dir).len(), 1, "{:?}", files(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where the file system has no links the file is copied, and still never over another.
#[test]
fn a_copy_takes_the_place_of_a_link_and_never_of_a_file() {
    let dir = scratch("copy");
    let (part, name) = (dir.join("part"), dir.join("name"));
    std::fs::write(&part, b"new").unwrap();
    copy_new(&part, &name).unwrap();
    assert_eq!(std::fs::read(&name).unwrap(), b"new");
    std::fs::write(&part, b"newer").unwrap();
    assert_eq!(copy_new(&part, &name).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&name).unwrap(), b"new");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_page_is_asked_for_under_our_own_name() {
    let server = Server::listed(vec![("/", html("<p>hello</p>"))]);
    page_with(&server.url("/"), &local(0), 1_000).unwrap();
    let head = server.heads().join("\n").to_lowercase();
    assert!(head.contains("yantrikos") && !head.contains("chrome"), "{head}");
}

#[test]
fn a_file_of_unknown_completeness_never_replaces_one_that_exists() {
    let dir = scratch("beside");
    let server = Server::listed(vec![("/a.zip", Reply::Chunked { body: vec![3u8; 50] })]);
    let target = dir.join("a.zip");
    std::fs::write(&target, b"the good file").unwrap();
    let first = download(&server.url("/a.zip"), &local(0), 10_000, &target).unwrap();
    assert_eq!((first.complete, first.path.file_name().unwrap().to_str().unwrap()), (Complete::Unknown, "a (2).zip"));
    let second = download(&server.url("/a.zip"), &local(0), 10_000, &target).unwrap();
    assert_eq!(second.path.file_name().unwrap().to_str().unwrap(), "a (3).zip");
    assert_eq!(std::fs::read(&target).unwrap(), b"the good file");
    assert_eq!(std::fs::read(&first.path).unwrap(), vec![3u8; 50]);
    assert_eq!(files(&dir).len(), 3, "{:?}", files(&dir));
    // A name with no extension, and a hidden one, are numbered at the end.
    let plain = dir.join("README");
    std::fs::write(&plain, b"x").unwrap();
    let got = download(&server.url("/a.zip"), &local(0), 10_000, &plain).unwrap();
    assert_eq!(got.path.file_name().unwrap().to_str().unwrap(), "README (2)");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_name_lookup_is_inside_the_time_limit() {
    fn slow(_: &str) -> io::Result<Vec<SocketAddr>> {
        std::thread::sleep(Duration::from_secs(8));
        Ok(vec!["93.184.216.34:443".parse().unwrap()])
    }
    let started = Instant::now();
    let refused = open_with("https://slow-dns.example/", &Options::new(Duration::from_secs(1), 5), &[], 0, slow).unwrap_err();
    assert!(refused.contains("longer than 1 s"), "{refused}");
    // The lookup takes 8 s: stopping well before is the proof, whatever the runner's load.
    assert!(started.elapsed() < Duration::from_secs(6), "took {:?}", started.elapsed());
}

#[cfg(unix)]
#[test]
fn a_replaced_file_keeps_its_mode_a_long_name_works_and_a_download_asks_for_the_bytes_as_they_are() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("mode");
    let server = Server::listed(vec![("/a.gz", Reply::Page { content_type: "application/gzip", body: vec![0x1f, 0x8b, 8, 0] })]);
    let target = dir.join("file.gz");
    std::fs::write(&target, b"old").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    download(&server.url("/a.gz"), &local(0), 100, &target).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), vec![0x1f, 0x8b, 8, 0]);
    assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
    let long = dir.join(format!("{}.bin", "n".repeat(240)));
    download(&server.url("/a.gz"), &local(0), 100, &long).unwrap();
    assert_eq!(files(&dir).len(), 2);
    let head = server.heads().remove(0).to_ascii_lowercase();
    assert!(head.contains("accept-encoding: identity"), "{head}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn text_with_status_reads_an_error_page_and_follows_the_same_rules() {
    let secret = Server::unlisted(vec![("/history", html("SECRET"))]);
    let server = Server::listed(vec![
        ("/ok", html("fine")),
        ("/away", Reply::Redirect(secret.url("/history"))),
        ("/same", Reply::Redirect("/ok".to_string())),
    ]);
    assert_eq!(text_with_status(&server.url("/ok"), &local(0), &[], 100).unwrap(), (200, "fine".to_string()));
    assert_eq!(text_with_status(&server.url("/missing"), &local(0), &[], 100).unwrap().0, 404);
    assert_eq!(text_with_status(&server.url("/same"), &local(5), &[], 100).unwrap(), (200, "fine".to_string()));
    assert!(text_with_status(&server.url("/same"), &local(0), &[], 100).unwrap_err().contains("does not follow redirects"));
    let refused = text_with_status(&server.url("/away"), &local(5), &[], 100).unwrap_err();
    assert!(refused.contains("on this machine or a private network"), "{refused}");
    assert!(secret.requests().is_empty());
}

#[test]
fn a_host_is_checked_before_a_program_that_connects_itself_is_given_it() {
    let options = Options::new(Duration::from_secs(5), 0);
    for location in ["https://127.0.0.1/r.git", "https://localhost/r.git", "https://[::1]/r.git", "https://10.1.2.3/r.git", "https://[::ffff:7f00:1]/r.git"] {
        assert!(check_host(location, &options).unwrap_err().contains("on this machine or a private network"), "{location}");
    }
    assert!(check_host("https://user:pw@example.com/r.git", &options).unwrap_err().contains("user name or password"));
    assert!(check_host("http://example.com/r.git", &options).is_err());
    assert!(check_host("https://no-such-name.invalid/r.git", &options).is_err());
}

#[test]
fn an_address_that_two_readers_would_end_the_host_of_differently_is_ambiguous() {
    for location in [
        "https://example.com\\@127.0.0.1/", "https://example.com\t@127.0.0.1/",
        "https://exam\nple.com", "https://example.com @127.0.0.1/", "https://exa\u{7}mple.com/", "https://example.com/\u{200b}", "https://example.com/\u{2028}",
        "https://example.com/\u{feff}", "https://example.com/\u{0}", "https://example.com/\u{a0}",
    ] {
        assert!(ambiguity(location).is_some(), "{location:?}");
    }
    for location in ["https://example.com/", "https://example.com:8443/a/b?c=d&e=f;g#h", "https://example.com/%7Euser/%2F", "git@example.com:o/r.git", "https://example.com/é",
        "https://example.com/?q=C%3A%5CUsers", " https://example.com/\n"] {
        assert_eq!(ambiguity(location), None, "{location:?}");
    }
    // A coded backslash before the host makes a user name, which is refused for itself.
    for location in ["https://example.com%5c@127.0.0.1/", "https://example.com%5C@127.0.0.1/"] {
        assert!(parse(location, &Options::page(0)).unwrap_err().contains("user name or password"), "{location}");
    }
}

#[test]
fn a_page_says_the_address_it_really_came_from_after_its_redirects() {
    let server = Server::listed(vec![("/old", Reply::Redirect("/new?a=1&b=2".to_string())), ("/new", html("here")), ("/same", html("same"))]);
    let moved = page_with(&server.url("/old"), &local(5), PAGE_MOST_BYTES).unwrap();
    assert_eq!(moved.address, server.url("/new?a=1&b=2"));
    assert_eq!(page_with(&server.url("/same"), &local(5), PAGE_MOST_BYTES).unwrap().address, server.url("/same"));
}

#[test]
fn an_address_keeps_no_hidden_character_whatever_it_is() {
    for c in ['\u{0}', '\n', '\u{7}', '\u{ad}', '\u{34f}', '\u{200b}', '\u{200d}', '\u{200f}', '\u{202e}', '\u{2060}', '\u{2066}', '\u{2069}', '\u{061c}', '\u{180e}', '\u{2800}', '\u{3164}', '\u{fe0f}', '\u{feff}', '\u{fff9}', '\u{fffb}', '\u{e0001}', '\u{e0041}', '\u{e007f}', '\u{e0100}'] {
        assert!(ambiguity(&format!("https://example.com/a{c}b")).is_some(), "{c:?}");
    }
    for ok in ["https://example.com/a%20b", "https://example.com/\u{e9}", "https://example.com/\u{4e2d}", "https://example.com/%E2%80%AE"] {
        assert_eq!(ambiguity(ok), None, "{ok}");
    }
}

#[test]
fn a_name_that_is_not_on_the_internet_is_refused_without_a_lookup() {
    let options = Options::new(Duration::from_secs(5), 5);
    for host in ["intranet", "printer", "localhost.", "LOCALHOST.", "nas.local", "nas.local.", "router.lan", "db.internal", "db.internal.", "tv.home.arpa", "a.b.home.arpa"] {
        assert!(literal_refusal(&format!("https://{host}/"), &options).is_some(), "{host}");
    }
    for host in ["example.com", "example.com.", "local.example", "lan.example.com", "internal.example", "arpa.example", "home.arpa.example.com", "xn--bcher-kva.example"] {
        assert!(literal_refusal(&format!("https://{host}/"), &options).is_none(), "{host}");
    }
}

#[test]
fn an_address_that_can_never_be_read_is_refused_before_anything_is_asked() {
    let options = Options::page(PAGE_REDIRECTS);
    for (address, said) in [
        ("http://example.com/", "http"),
        ("ftp://example.com/", "ftp"),
        ("https://user:secret@example.com/", "user name"),
        ("https://user@example.com/", "user name"),
        ("https://127.0.0.1/", "private network"),
        ("https://[::1]/", "private network"),
        ("https://192.168.1.10/admin", "private network"),
        ("https://nas.local/", "private network"),
        ("https://printer/", "private network"),
        ("not an address", "not an address"),
        ("https://example.com/a\nb", "hidden character"),
        ("https://example.com/a\u{202e}b", "hidden character"),
        ("mailto:someone@example.com", "mailto"),
    ] {
        let refused = unreadable(address, &options).unwrap_or_else(|| panic!("{address:?} was not refused"));
        assert!(refused.contains(said), "{address:?}: {refused}");
        assert!(!refused.contains("secret"), "never the password: {refused}");
    }
    for address in ["https://example.com/", "https://example.com/a?b=1#c", "https://93.184.216.34/", "https://[2606:4700:4700::1111]/"] {
        assert_eq!(unreadable(address, &options), None, "{address}");
    }
}

#[test]
fn a_fetch_asks_whether_it_is_still_wanted_before_each_request_and_a_no_sends_nothing_more() {
    let server = Server::listed(vec![
        ("/a", Reply::Redirect("/b".to_string())),
        ("/b", Reply::Redirect("/c".to_string())),
        ("/c", html("the end")),
    ]);
    // Always wanted: the whole way, as `page_with`.
    let page = page_while(&server.url("/a"), &local(5), PAGE_MOST_BYTES, &|| true).unwrap();
    assert_eq!(page.text, "the end");
    assert_eq!(server.requests().len(), 3);
    // A Stop between the first answer and the redirect: the redirect is not followed.
    let looks = std::cell::Cell::new(0);
    let wanted = || {
        looks.set(looks.get() + 1);
        looks.get() < 2
    };
    let before = server.requests().len();
    let refused = page_while(&server.url("/a"), &local(5), PAGE_MOST_BYTES, &wanted).unwrap_err();
    assert!(refused.contains("no longer wanted"), "{refused}");
    assert_eq!(server.requests().len() - before, 1, "only the first address was asked; the redirect was not followed");
    // Not wanted from the start: nothing is sent at all.
    let before = server.requests().len();
    assert!(page_while(&server.url("/c"), &local(5), PAGE_MOST_BYTES, &|| false).is_err());
    assert_eq!(server.requests().len(), before);
}
