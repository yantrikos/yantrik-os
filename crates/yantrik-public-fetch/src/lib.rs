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
//! What a **person** fetches by hand is not decided here: that may come from a NAS at home.

use std::io::{self, Read};
use std::net::{SocketAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use yantrik_address_place::{place_of, Place};

mod text;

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
}

fn system_lookup(netloc: &str) -> io::Result<Vec<SocketAddr>> {
    Ok(netloc.to_socket_addrs()?.collect())
}

impl ureq::Resolver for InternetOnly {
    fn resolve(&self, netloc: &str) -> io::Result<Vec<SocketAddr>> {
        checked((self.lookup)(netloc)?, self.also)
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
    let deadline = options.timeout.map(|limit| (Instant::now() + limit, limit));
    let mut here = parse(location, options)?;
    for hop in 0..=options.redirects {
        // A new agent for every hop: nothing, a cookie least of all, is carried to the next.
        let mut builder = ureq::AgentBuilder::new().redirects(0).resolver(InternetOnly { lookup, also: options.also_allow });
        if let Some((end, limit)) = deadline {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(too_slow(limit));
            }
            builder = builder.timeout(left);
        }
        let mut request = builder.build().get(here.as_str());
        for (name, value) in headers {
            request = request.set(name, value);
        }
        if resume_from > 0 {
            request = request.set("Range", &format!("bytes={resume_from}-"));
        }
        let response = match request.call() {
            Ok(response) => response,
            Err(ureq::Error::Status(code, _)) => return Err(format!("server said HTTP {code}")),
            Err(ureq::Error::Transport(t)) => return Err(transport(&t, &here, deadline.map(|(_, limit)| limit))),
        };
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
    let mut bytes = Vec::new();
    reader
        .take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => "the server stopped sending before the time was up".to_string(),
            _ => format!("the body could not be read ({})", e.kind()),
        })?;
    if bytes.len() as u64 > most {
        return Err(format!("the body is larger than {} bytes", most));
    }
    Ok(bytes)
}

/// The types a page may have.
const PAGE_TYPES: [&str; 3] = ["text/html", "application/xhtml+xml", "text/plain"];

/// The page at `location`: its text (HTML or plain), at most [`PAGE_MOST_BYTES`], in
/// [`PAGE_TIMEOUT`], with `redirects` hops followed.
pub fn page(location: &str, redirects: usize) -> Result<String, String> {
    page_with(location, &Options::page(redirects), PAGE_MOST_BYTES)
}

/// [`page`] with the limits given.
pub fn page_with(location: &str, options: &Options, most_bytes: u64) -> Result<String, String> {
    page_through(location, options, most_bytes, system_lookup)
}

fn page_through(
    location: &str,
    options: &Options,
    most_bytes: u64,
    lookup: fn(&str) -> io::Result<Vec<SocketAddr>>,
) -> Result<String, String> {
    let headers = [
        ("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36"),
        ("Accept", "text/html,application/xhtml+xml,text/plain;q=0.9"),
        ("Accept-Language", "en-US,en;q=0.5"),
    ];
    let response = open_with(location, options, &headers, 0, lookup)?;
    if !(200..300).contains(&response.status()) {
        return Err(format!("server said HTTP {}", response.status()));
    }
    let content_type = response.header("content-type").unwrap_or_default().to_string();
    if !PAGE_TYPES.contains(&text::media_type(&content_type).as_str()) {
        return Err(match text::media_type(&content_type).as_str() {
            "" => "the server did not say what the page is".to_string(),
            other => format!("that is {other}, not a page: only HTML and plain text are read"),
        });
    }
    let body = read_capped(response.into_reader(), most_bytes).map_err(|e| format!("the page: {e}"))?;
    Ok(decode(&body, &content_type))
}

#[cfg(test)]
mod tests;
