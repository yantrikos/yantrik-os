//! The one checked way to get something from an address on the internet, for somebody else.
//!
//! A program that fetches what an agent, a model or a service named runs as the person, on the
//! person's machine: an address that leads to the model gateway, the egress doors, the
//! companion's own server on the loopback or a router on the LAN must not be reachable through
//! it, however the address is written and wherever a redirect leads. So everybody who fetches for
//! somebody else fetches through here, and the rules are written once:
//!
//! - The address is parsed with `url::Url`, never judged by its characters (`&` and `;` are
//!   ordinary). It is `https` only, also after a redirect, and carries no user name or password.
//! - The check is the resolver ureq connects through, so the address that was checked is the
//!   address connected to: there is no second lookup for a rebinding name to change. Every address
//!   a name gives must be `Place::Internet` (`yantrik_address_place`); one private address among
//!   public ones refuses the name.
//! - Redirects are followed by hand, [`Options::redirects`] at most, each one joined, parsed and
//!   checked like the first address.
//! - One time limit for the whole request, redirects and the reading of the body included, and one
//!   cap for the body, both given by the caller. No cookies (each hop is a new agent), no referrer,
//!   no proxy taken from the environment.
//! - An error is a sentence a person can read. It never carries the user name, the password or the
//!   query of an address, only the host.
//!
//! A long page is read, not refused: a page's first [`PAGE_MOST_BYTES`] come back with `cut` set. Anything
//! else (a picture, a download, JSON) over its cap is an error, because half of it is no use.
//!
//! What a **person** fetches by hand is not decided here: that may come from a NAS at home.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use yantrik_address_place::{place_of, Place};

mod text;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use text::decode;

/// How a fetch is held.
#[derive(Clone, Copy)]
pub struct Options {
    /// The time the whole request may take, redirects and reading the body included. `None` is for
    /// a file that may take hours, which its caller watches for stalls itself.
    pub timeout: Option<Duration>,
    /// How many redirects are followed. With `0` a redirect is an error.
    pub redirects: usize,
    /// Also allow `http`. Only for a caller that always did (the download manager); a page is
    /// `https` only.
    pub plain_http: bool,
    /// An address the internet check lets through as well. For a test's own server on the
    /// loopback, and set only under `cfg(test)` by the callers; `None` in every program.
    pub also_allow: Option<fn(&SocketAddr) -> bool>,
}

impl Options {
    /// `https` only, a time limit, `redirects` hops.
    pub fn new(timeout: Duration, redirects: usize) -> Options {
        Options { timeout: Some(timeout), redirects, plain_http: false, also_allow: None }
    }

    /// What a page is held to: [`PAGE_TIMEOUT`], and `redirects` hops.
    pub fn page(redirects: usize) -> Options {
        Options::new(PAGE_TIMEOUT, redirects)
    }
}

/// The time a page may take.
pub const PAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// The most a page may be.
pub const PAGE_MOST_BYTES: u64 = 1024 * 1024;
/// How many redirects a page's fetch follows.
pub const PAGE_REDIRECTS: usize = 5;

const REFUSED: &str = "this address is on this machine or a private network";

fn permitted(addr: &SocketAddr, also: Option<fn(&SocketAddr) -> bool>) -> bool {
    place_of(addr.ip()) == Place::Internet || also.is_some_and(|f| f(addr))
}

/// The answer a name may give: every address in it is the internet, or the name is refused.
fn checked(all: Vec<SocketAddr>, also: Option<fn(&SocketAddr) -> bool>) -> io::Result<Vec<SocketAddr>> {
    if all.is_empty() || !all.iter().all(|addr| permitted(addr, also)) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, REFUSED));
    }
    Ok(all)
}

/// Resolves a name once and hands ureq only a list in which every address is the internet.
struct InternetOnly {
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
    also: Option<fn(&SocketAddr) -> bool>,
    /// When the whole fetch is out of time. ureq's own limit does not start until it is connected.
    end: Option<Instant>,
}

fn system_lookup(netloc: &str) -> io::Result<Vec<SocketAddr>> {
    Ok(netloc.to_socket_addrs()?.collect())
}

/// The lookup in a thread of its own, waited for only as long as time is left: a name server that
/// does not answer cannot hold the fetch past its limit (the thread ends when the system's lookup does).
fn lookup_within(lookup: fn(&str) -> io::Result<Vec<SocketAddr>>, netloc: &str, end: Option<Instant>) -> io::Result<Vec<SocketAddr>> {
    let Some(end) = end else { return lookup(netloc) };
    let (sender, receiver) = std::sync::mpsc::channel();
    let netloc = netloc.to_string();
    std::thread::spawn(move || {
        let _ = sender.send(lookup(&netloc));
    });
    receiver
        .recv_timeout(end.saturating_duration_since(Instant::now()))
        .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "the name lookup took too long")))
}

impl ureq::Resolver for InternetOnly {
    fn resolve(&self, netloc: &str) -> io::Result<Vec<SocketAddr>> {
        checked(lookup_within(self.lookup, netloc, self.end)?, self.also)
    }
}

/// `location` as an address this crate will fetch: parsed, `https` (or `http` if allowed), with a
/// host and no user name or password.
pub fn parse(location: &str, options: &Options) -> Result<url::Url, String> {
    let parsed = url::Url::parse(location).map_err(|_| "this is not an address".to_string())?;
    vet(parsed, options).map_err(|why| format!("this is {why}"))
}

fn vet(parsed: url::Url, options: &Options) -> Result<url::Url, String> {
    let scheme_ok = parsed.scheme() == "https" || (options.plain_http && parsed.scheme() == "http");
    if !scheme_ok {
        return Err(format!("a {} address; only {} is fetched", parsed.scheme(), only(options)));
    }
    if parsed.host().is_none() {
        return Err("an address with no host".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("an address with a user name or password in it".to_string());
    }
    Ok(parsed)
}

fn only(options: &Options) -> &'static str {
    if options.plain_http { "http and https" } else { "https" }
}

/// What a redirect from `base` to `location` leads to, or why not.
fn next_hop(base: &url::Url, location: &str, options: &Options) -> Result<url::Url, String> {
    let next = base
        .join(location)
        .map_err(|_| format!("{} sent a redirect this program cannot follow", shown(base)))?;
    vet(next, options).map_err(|why| format!("the server redirected to {why}"))
}

/// Where an address is, for a sentence: the host, never the user name, password, path or query.
fn shown(url: &url::Url) -> String {
    url.host_str().map_or_else(|| "the server".to_string(), |host| host.to_string())
}

/// Whether an address names a place that is not the internet outright, before anything is queued:
/// the literals (`127.0.0.1`, `[::1]`, `localhost`) need no lookup. A name that merely resolves to
/// one is refused when a fetch connects.
pub fn literal_refusal(location: &str, options: &Options) -> Option<String> {
    let parsed = url::Url::parse(location).ok()?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let ip = match parsed.host()? {
        url::Host::Ipv4(ip) => ip.into(),
        url::Host::Ipv6(ip) => ip.into(),
        url::Host::Domain(name) if name.eq_ignore_ascii_case("localhost") => std::net::Ipv4Addr::LOCALHOST.into(),
        url::Host::Domain(_) => return None,
    };
    (!permitted(&SocketAddr::new(ip, port), options.also_allow)).then(|| format!("{REFUSED}: {ip}"))
}

/// Send the request for `location` and hand back the response that is not a redirect, from byte
/// `resume_from` if that is not zero. `headers` go with every hop. `Err` is a sentence.
pub fn open(location: &str, options: &Options, headers: &[(&str, &str)], resume_from: u64) -> Result<ureq::Response, String> {
    open_with(location, options, headers, resume_from, system_lookup)
}

fn open_with(
    location: &str,
    options: &Options,
    headers: &[(&str, &str)],
    resume_from: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<ureq::Response, String> {
    let response = hops(location, options, headers, resume_from, lookup)?;
    match response.status() {
        400.. => Err(format!("server said HTTP {}", response.status())),
        _ => Ok(response),
    }
}

/// The response that is not a redirect, whatever its status, after the redirects are followed.
fn hops(
    location: &str,
    options: &Options,
    headers: &[(&str, &str)],
    resume_from: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<ureq::Response, String> {
    let deadline = options.timeout.map(|limit| (Instant::now() + limit, limit));
    let mut here = parse(location, options)?;
    for hop in 0..=options.redirects {
        let response = send("GET", &here, options, deadline, headers, resume_from, lookup)?;
        if !(300..400).contains(&response.status()) {
            return Ok(response);
        }
        let Some(location) = response.header("location") else { return Ok(response) };
        if hop == options.redirects {
            break;
        }
        here = next_hop(&here, location, options)?;
    }
    Err(match options.redirects {
        0 => "the server redirected, and this fetch does not follow redirects".to_string(),
        n => format!("more than {n} redirects"),
    })
}

/// One request to `here`, whatever the status is: an `Err` is only a sentence for what kept the
/// server from answering at all.
fn send(
    method: &str,
    here: &url::Url,
    options: &Options,
    deadline: Option<(Instant, Duration)>,
    headers: &[(&str, &str)],
    resume_from: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<ureq::Response, String> {
    // A new agent for every hop: nothing, a cookie least of all, is carried to the next.
    let end = deadline.map(|(end, _)| end);
    let mut builder = ureq::AgentBuilder::new().redirects(0).resolver(InternetOnly { lookup, also: options.also_allow, end });
    if let Some((end, limit)) = deadline {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(too_slow(limit));
        }
        builder = builder.timeout(left);
    }
    let mut request = builder.build().request(method, here.as_str());
    for (name, value) in headers {
        request = request.set(name, value);
    }
    if resume_from > 0 {
        request = request.set("Range", &format!("bytes={resume_from}-"));
    }
    match request.call() {
        Ok(response) | Err(ureq::Error::Status(_, response)) => Ok(response),
        Err(ureq::Error::Transport(t)) => Err(transport(&t, here, deadline.map(|(_, limit)| limit))),
    }
}

/// The text at `location` and the status it came with, an error status included: for a caller that
/// reads what a server says on a refusal (a bot check). At most `most_bytes` of it, any type, read
/// as a page is; `headers` go with every hop, so none may carry a secret unless `options` follows
/// no redirect.
pub fn text_with_status(location: &str, options: &Options, headers: &[(&str, &str)], most_bytes: u64) -> Result<(u16, String), String> {
    let response = hops(location, options, headers, 0, system_lookup)?;
    let (status, content_type) = (response.status(), response.header("content-type").unwrap_or_default().to_string());
    let (bytes, more) = read_most(response.into_reader(), most_bytes).map_err(|e| format!("the page: {e}"))?;
    Ok((status, decode(&bytes, &content_type, more)))
}

/// Whether the host of `location` is on the internet: parsed as [`parse`] does, then looked up (within
/// the time limit) and every address it gives checked. For a program that is not fetched through this
/// crate but connects itself (git); the address it connects to is its own lookup, so this narrows
/// what a name may lead to and does not close a rebinding between the two.
pub fn check_host(location: &str, options: &Options) -> Result<(), String> {
    let parsed = parse(location, options)?;
    if let Some(refused) = literal_refusal(location, options) {
        return Err(refused);
    }
    let netloc = format!("{}:{}", parsed.host_str().unwrap_or_default(), parsed.port_or_known_default().unwrap_or(443));
    let end = options.timeout.map(|limit| Instant::now() + limit);
    let found = lookup_within(system_lookup, &netloc, end)
        .map_err(|e| format!("the name {} could not be looked up ({})", shown(&parsed), e.kind()))?;
    checked(found, options.also_allow).map(drop).map_err(|e| format!("{e} ({})", shown(&parsed)))
}

/// The status line and the headers of the response to one `HEAD` request for `location`, as text.
/// A redirect is shown, never followed: what it says is what the person or the model asked for.
pub fn head(location: &str, options: &Options) -> Result<String, String> {
    let deadline = options.timeout.map(|limit| (Instant::now() + limit, limit));
    let here = parse(location, options)?;
    let response = send("HEAD", &here, options, deadline, &[], 0, system_lookup)?;
    let mut shown = format!("{} {} {}\n", response.http_version(), response.status(), response.status_text());
    for name in response.headers_names() {
        for value in response.all(&name) {
            shown.push_str(&format!("{name}: {value}\n"));
        }
    }
    Ok(shown)
}

fn too_slow(limit: Duration) -> String {
    format!("the server took longer than {} s", limit.as_secs().max(1))
}

/// A transport failure as a sentence: ureq's own text starts with the whole address.
fn transport(error: &ureq::Transport, url: &url::Url, limit: Option<Duration>) -> String {
    use ureq::ErrorKind;
    let from = shown(url);
    let refused = std::error::Error::source(error)
        .and_then(|source| source.downcast_ref::<io::Error>())
        .filter(|io| io.kind() == io::ErrorKind::PermissionDenied && io.to_string() == REFUSED);
    if refused.is_some() {
        return format!("{REFUSED} ({from})");
    }
    let timed_out = std::error::Error::source(error)
        .and_then(|source| source.downcast_ref::<io::Error>())
        .is_some_and(|io| matches!(io.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock));
    match (error.kind(), limit) {
        (_, Some(limit)) if timed_out => too_slow(limit),
        (ErrorKind::Dns, _) => format!("the name {from} could not be found"),
        (ErrorKind::ConnectionFailed, _) => format!("{from} could not be connected to"),
        (ErrorKind::InvalidUrl | ErrorKind::UnknownScheme, _) => "that is not an address this program fetches".to_string(),
        (kind, _) => format!("{from} could not be fetched ({kind})"),
    }
}

/// Read `reader` to its end, refusing more than `most` bytes. One byte past the cap is read to tell
/// a body that is exactly the cap from one that is longer.
pub fn read_capped(reader: impl Read, most: u64) -> Result<Vec<u8>, String> {
    match read_most(reader, most)? {
        (bytes, false) => Ok(bytes),
        (_, true) => Err(larger_than(most)),
    }
}

/// The first `most` bytes of `reader`, and whether there was more.
fn read_most(reader: impl Read, most: u64) -> Result<(Vec<u8>, bool), String> {
    let mut bytes = Vec::new();
    reader.take(most.saturating_add(1)).read_to_end(&mut bytes).map_err(read_failed)?;
    let more = bytes.len() as u64 > most;
    bytes.truncate(most as usize);
    Ok((bytes, more))
}

fn larger_than(most: u64) -> String {
    format!("the body is larger than {most} bytes")
}

fn read_failed(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "the server stopped sending before the time was up".to_string(),
        _ => format!("the body could not be read ({})", e.kind()),
    }
}

/// The types a page may have. Only these are cut at the cap and read on from the beginning.
pub const PAGE_TYPES: [&str; 3] = ["text/html", "application/xhtml+xml", "text/plain"];

/// What was fetched: its bytes, its `Content-Type`, and whether it goes on past the cap (only a page
/// does; anything else over the cap is an error).
#[derive(Debug)]
pub struct Body {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub cut: bool,
}

/// The body at `location`, at most `most_bytes`, of one of the `allowed` media types (any, if the
/// list is empty). A page type over the cap comes back cut; another type over it is refused.
pub fn body(location: &str, options: &Options, most_bytes: u64, allowed: &[&str]) -> Result<Body, String> {
    body_through(location, options, most_bytes, allowed, system_lookup)
}

fn body_through(
    location: &str,
    options: &Options,
    most_bytes: u64,
    allowed: &[&str],
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<Body, String> {
    let headers = [
        ("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36"),
        ("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5"),
        ("Accept-Language", "en-US,en;q=0.5"),
    ];
    let response = open_with(location, options, &headers, 0, lookup)?;
    if !(200..300).contains(&response.status()) {
        return Err(format!("server said HTTP {}", response.status()));
    }
    let content_type = response.header("content-type").unwrap_or_default().to_string();
    let media = text::media_type(&content_type);
    if !allowed.is_empty() && !allowed.contains(&media.as_str()) {
        return Err(match media.as_str() {
            "" => "the server did not say what the page is".to_string(),
            other => format!("that is {other}, not a page: only HTML and plain text are read"),
        });
    }
    let (bytes, more) = read_most(response.into_reader(), most_bytes).map_err(|e| format!("the page: {e}"))?;
    if more && !PAGE_TYPES.contains(&media.as_str()) {
        return Err(format!("the page: {}", larger_than(most_bytes)));
    }
    Ok(Body { bytes, content_type, cut: more })
}

/// A page as text, and whether it goes on past what was read.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub text: String,
    pub cut: bool,
}

/// The page at `location`: its text (HTML or plain), the first [`PAGE_MOST_BYTES`] of it, in
/// [`PAGE_TIMEOUT`], with `redirects` hops followed.
pub fn page(location: &str, redirects: usize) -> Result<Page, String> {
    page_with(location, &Options::page(redirects), PAGE_MOST_BYTES)
}

/// [`page`] with the limits given.
pub fn page_with(location: &str, options: &Options, most_bytes: u64) -> Result<Page, String> {
    let got = body(location, options, most_bytes, &PAGE_TYPES)?;
    Ok(Page { text: decode(&got.bytes, &got.content_type, got.cut), cut: got.cut })
}

/// Fetch `location` into the file `to`: at most `most_bytes`, whatever its type, through the same
/// checks as a page. The bytes go to a new file beside `to` and are renamed over it when they are
/// whole; a download that fails for any reason leaves nothing, and leaves what was at `to` alone.
/// The number of bytes written.
pub fn download(location: &str, options: &Options, most_bytes: u64, to: &Path) -> Result<u64, String> {
    // `identity`: the bytes as the server has them, so that a `.gz` is stored as it is.
    let response = open(location, options, &[("User-Agent", "yantrik-os"), ("Accept-Encoding", "identity")], 0)?;
    if !(200..300).contains(&response.status()) {
        return Err(format!("server said HTTP {}", response.status()));
    }
    let promised = response.header("content-length").and_then(|n| n.parse::<u64>().ok());
    if promised.is_some_and(|n| n > most_bytes) {
        return Err(larger_than(most_bytes));
    }
    // ureq 2 takes a connection that breaks inside a chunk for the end of the body, so a chunked
    // download cannot be told from a whole one, and one that has a length is checked against it.
    let chunked = response.header("transfer-encoding").is_some_and(|coding| coding.to_ascii_lowercase().contains("chunked"));
    if chunked {
        return Err("the download: the server sends it in chunks, and a connection that broke off could not be told from its end".to_string());
    }
    let mut part = Part::beside(to)?;
    let mut reader = response.into_reader().take(most_bytes.saturating_add(1));
    let written = io::copy(&mut reader, &mut part.file).map_err(|e| format!("the download: {}", read_failed(e)))?;
    if written > most_bytes {
        return Err(larger_than(most_bytes));
    }
    if promised.is_some_and(|n| n != written) {
        return Err(format!("the download: the server promised {} bytes and sent {written}", promised.unwrap_or_default()));
    }
    part.file.flush().map_err(|e| format!("the file could not be written ({})", e.kind()))?;
    part.finish(to)?;
    Ok(written)
}

/// The file a download is written to until it is whole. Dropped without `finish`, it is removed.
struct Part {
    path: PathBuf,
    file: std::fs::File,
    finished: bool,
}

impl Part {
    fn beside(to: &Path) -> Result<Part, String> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        to.file_name().ok_or("the path has no file name")?;
        // A short name, whatever the target's is: a file name may be 255 bytes, and a name of 240 plus a suffix is over.
        let path = to.with_file_name(format!(".yf{}-{}.part", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("the file could not be created ({})", e.kind()))?;
        Ok(Part { path, file, finished: false })
    }

    fn finish(mut self, to: &Path) -> Result<(), String> {
        // A file that is replaced keeps its mode (a 0600 file does not become 0644).
        if let Ok(old) = std::fs::metadata(to) {
            let _ = self.file.set_permissions(old.permissions());
        }
        std::fs::rename(&self.path, to).map_err(|e| format!("the file could not be put in place ({})", e.kind()))?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests;
