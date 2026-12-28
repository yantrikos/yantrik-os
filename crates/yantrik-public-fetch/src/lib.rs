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
/// Who asks, said as it is. As "Chrome/136" the reader was turned away by Wikipedia (429) and Medium (403) and given an empty page
/// by ESPN, which see that the connection is not Chrome's; none of the twenty sites tried was better with that name (27 Dec 2026).
pub const USER_AGENT: &str = "Mozilla/5.0 (compatible; YantrikOS/1.0; +https://yantrikos.com)";
/// The most a page may be.
pub const PAGE_MOST_BYTES: u64 = 1024 * 1024;
/// How many redirects a page's fetch follows.
pub const PAGE_REDIRECTS: usize = 5;

/// What a fetch says when its caller no longer wants it (a Stop, Private mode, the end of the turn): nothing more was sent.
pub const NOT_WANTED: &str = "the request is no longer wanted (stopped, or the turn ended), so nothing more was sent";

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

/// Why `location` cannot be handed as text to a program that reads addresses its own way (git, a
/// browser), and `None` when it can. A backslash, white space, a control or invisible character, or an
/// encoded backslash is a place where two readers end the host differently: the one that checked reads
/// `example.com`, the one that connects reads `127.0.0.1`. Whatever passes should still be handed on as
/// [`parse`] wrote it back, never as it came.
pub fn ambiguity(location: &str) -> Option<String> {
    let odd = |c: char| c == '\\' || c.is_whitespace() || yantrik_invisible::is_hidden(c);
    // Not `%5c`: before the host it can only be part of a user name, which is refused, and after it a search for a Windows path has it.
    location
        .trim_matches([' ', '\t', '\r', '\n']) // as the parser does; nothing else that is white or hidden
        .contains(odd)
        .then(|| "the address has a backslash, white space or a hidden character in it; write it percent-encoded".to_string())
}

/// Why `location` can never be read as a page, before anything is asked of anyone (a person's card included): not an address,
/// not `https`, no host, a user name or password in it, a hidden character, or a place that is not the internet outright. `None`
/// does not mean it will be read: a name that merely resolves to a private address is refused when a fetch connects.
pub fn unreadable(location: &str, options: &Options) -> Option<String> {
    parse(location, options).err().or_else(|| ambiguity(location)).or_else(|| literal_refusal(location, options))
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
/// the literals (`127.0.0.1`, `[::1]`, `localhost`) and the names that are only ever a local network's
/// (a name with no dot, `*.local`, `*.lan`, `*.internal`, `*.home.arpa`) need no lookup. A name that
/// merely resolves to a private address is refused when a fetch connects.
pub fn literal_refusal(location: &str, options: &Options) -> Option<String> {
    let parsed = url::Url::parse(location).ok()?;
    let port = parsed.port_or_known_default().unwrap_or(80);
    let ip = match parsed.host()? {
        url::Host::Ipv4(ip) => ip.into(),
        url::Host::Ipv6(ip) => ip.into(),
        url::Host::Domain(name) if is_local_name(name) => return Some(format!("{REFUSED}: {name}")),
        url::Host::Domain(_) => return None,
    };
    (!permitted(&SocketAddr::new(ip, port), options.also_allow)).then(|| format!("{REFUSED}: {ip}"))
}

/// Whether a host name can only be on this machine or a local network. The dot at the end of a name
/// (`localhost.`) makes no difference.
fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    !name.contains('.') || name == "localhost" || ["local", "lan", "internal", "home.arpa", "localhost"].iter().any(|tld| name.ends_with(&format!(".{tld}")))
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
    open_while(location, options, headers, resume_from, lookup, &|| true)
}

fn open_while(
    location: &str,
    options: &Options,
    headers: &[(&str, &str)],
    resume_from: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
    wanted: &dyn Fn() -> bool,
) -> Result<ureq::Response, String> {
    let response = hops_while(location, options, headers, resume_from, lookup, wanted)?;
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
    hops_while(location, options, headers, resume_from, lookup, &|| true)
}

/// [`hops`], asking `wanted` before each request, the first and every redirect's: a no sends nothing more.
fn hops_while(
    location: &str,
    options: &Options,
    headers: &[(&str, &str)],
    resume_from: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
    wanted: &dyn Fn() -> bool,
) -> Result<ureq::Response, String> {
    let deadline = options.timeout.map(|limit| (Instant::now() + limit, limit));
    let mut here = parse(location, options)?;
    for hop in 0..=options.redirects {
        if !wanted() {
            return Err(NOT_WANTED.to_string());
        }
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
    /// The address it came from, after the redirects.
    pub address: String,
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
    body_while(location, options, most_bytes, allowed, lookup, &|| true)
}

fn body_while(
    location: &str,
    options: &Options,
    most_bytes: u64,
    allowed: &[&str],
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
    wanted: &dyn Fn() -> bool,
) -> Result<Body, String> {
    let headers = [
        ("User-Agent", USER_AGENT),
        ("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5"),
        ("Accept-Language", "en-US,en;q=0.5"),
    ];
    let response = open_while(location, options, &headers, 0, lookup, wanted)?;
    if !(200..300).contains(&response.status()) {
        return Err(format!("server said HTTP {}", response.status()));
    }
    let content_type = response.header("content-type").unwrap_or_default().to_string();
    let address = response.get_url().to_string();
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
    Ok(Body { bytes, content_type, cut: more, address })
}

/// A page as text, and whether it goes on past what was read.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub text: String,
    pub cut: bool,
    /// The address it came from, after the redirects.
    pub address: String,
}

/// The page at `location`: its text (HTML or plain), the first [`PAGE_MOST_BYTES`] of it, in
/// [`PAGE_TIMEOUT`], with `redirects` hops followed.
pub fn page(location: &str, redirects: usize) -> Result<Page, String> {
    page_with(location, &Options::page(redirects), PAGE_MOST_BYTES)
}

/// [`page`] with the limits given.
pub fn page_with(location: &str, options: &Options, most_bytes: u64) -> Result<Page, String> {
    let got = body(location, options, most_bytes, &PAGE_TYPES)?;
    Ok(Page { text: decode(&got.bytes, &got.content_type, got.cut), cut: got.cut, address: got.address })
}

/// [`page_with`], asking `wanted` before each request it sends, the first and every redirect's: when it says no, nothing more is
/// sent and the answer is an error. For a caller whose person can stop it (the shell's `web_fetch`).
pub fn page_while(location: &str, options: &Options, most_bytes: u64, wanted: &dyn Fn() -> bool) -> Result<Page, String> {
    let got = body_while(location, options, most_bytes, &PAGE_TYPES, system_lookup, wanted)?;
    Ok(Page { text: decode(&got.bytes, &got.content_type, got.cut), cut: got.cut, address: got.address })
}

/// Fetch `location` into the file `to`: at most `most_bytes`, whatever its type, through the same
/// checks as a page. The bytes go to a new file beside `to` and are renamed over it when they are
/// whole; a download that fails for any reason leaves nothing, and leaves what was at `to` alone.
/// What came back says how many bytes, where the file is, and whether it is known to be whole
/// ([`Complete`]): a server that states no length cannot be told from one that broke off, so that file
/// is kept, never replaces one that exists, and is saved beside it when there is one.
pub fn download(location: &str, options: &Options, most_bytes: u64, to: &Path) -> Result<Downloaded, String> {
    // `identity`: the bytes as the server has them, so that a `.gz` is stored as it is.
    let response = open(location, options, &[("User-Agent", "yantrik-os"), ("Accept-Encoding", "identity")], 0)?;
    // Only a 200 is the file: a 206 that nobody asked for is a part of it, with the part's own length.
    if response.status() != 200 {
        return Err(format!("server said HTTP {}", response.status()));
    }
    // A stated length is the only way to know a download is whole: ureq 2 takes a body that is chunked, or
    // ended by closing, to be over wherever it stops. A break it does notice is an error in every form.
    let chunked = response.header("transfer-encoding").is_some_and(|coding| coding.to_ascii_lowercase().contains("chunked"));
    let promised = response.header("content-length").and_then(|n| n.parse::<u64>().ok()).filter(|_| !chunked);
    if promised.is_some_and(|n| n > most_bytes) {
        return Err(larger_than(most_bytes));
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
    let complete = if promised.is_some() { Complete::Yes } else { Complete::Unknown };
    let path = part.finish(to, complete)?;
    Ok(Downloaded { bytes: written, path, complete })
}

/// What is said of a file whose length the server did not state.
pub const UNKNOWN_LENGTH: &str = "The server did not say how long this file is, so it cannot be told whether it is complete.";

/// Whether a download is the whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Complete {
    /// The server stated a length and that many bytes came.
    Yes,
    /// The server stated no length (chunks, or the connection simply closed), so a break that was not
    /// noticed cannot be told from the end. No caller may read this as whole.
    Unknown,
}

/// What a download left: how many bytes, where, and whether it is known to be whole.
#[derive(Debug)]
pub struct Downloaded {
    pub bytes: u64,
    pub path: PathBuf,
    pub complete: Complete,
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

    /// Put the file in place and say where it went. A whole file replaces what is at `to` (and keeps its
    /// mode: a 0600 file does not become 0644); one of unknown completeness never does, and goes to the
    /// first free `name (2).ext`, `name (3).ext`, ... (a link, which fails if the name is taken, so a file
    /// that appears meanwhile is not replaced either).
    fn finish(mut self, to: &Path, complete: Complete) -> Result<PathBuf, String> {
        let placed = match complete {
            Complete::Yes => {
                if let Ok(old) = std::fs::metadata(to) {
                    let _ = self.file.set_permissions(old.permissions());
                }
                std::fs::rename(&self.path, to).map(|()| to.to_path_buf())
            }
            Complete::Unknown => (1..)
                .map(|n| numbered(to, n))
                .find_map(|name| match place_new(&self.path, &name) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                    other => Some(other.map(|()| name)),
                })
                .unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into())),
        };
        let path = placed.map_err(|e| format!("the file could not be put in place ({})", e.kind()))?;
        self.finished = complete == Complete::Yes;
        Ok(path)
    }
}

/// Put `part` at `name`, only if nothing is there: a link where the file system has them, a copy where not (a USB stick).
fn place_new(part: &Path, name: &Path) -> io::Result<()> {
    match std::fs::hard_link(part, name) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => copy_new(part, name),
        linked => linked,
    }
}

fn copy_new(part: &Path, name: &Path) -> io::Result<()> {
    let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(name)?;
    let copied = std::fs::File::open(part).and_then(|mut from| io::copy(&mut from, &mut to)).and_then(|_| to.flush());
    if copied.is_err() {
        let _ = std::fs::remove_file(name);
    }
    copied
}

/// `to` for the first try, and `name (2).ext` and on for the next ones.
fn numbered(to: &Path, n: u32) -> PathBuf {
    if n == 1 {
        return to.to_path_buf();
    }
    let stem = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match to.extension() {
        Some(ext) => format!("{stem} ({n}).{}", ext.to_string_lossy()),
        None => format!("{stem} ({n})"),
    };
    to.with_file_name(name)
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
