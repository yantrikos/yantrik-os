//! A page the person is shown, served to their browser from this machine only (#2153).
//!
//! A page opened as a `file:` page can display what the browser may show of the person's files. Served as
//! `http://127.0.0.1:<port>/<32 random hex>/<file>` the browser itself keeps it from drawing or reading `file:`,
//! and the random part stands for ONE folder, the page's own. Nothing listens until the first page is shown, and
//! then only on 127.0.0.1. Only `GET` and `HEAD`, only for the `Host` `127.0.0.1:<port>`, only regular files below
//! the folder: no `..`, no hidden name, no link that leaves it, no second name, nothing that runs. The file is
//! opened first and looked at after (`fstat` on the open file), with `O_NONBLOCK`, so that a named pipe in the folder
//! is refused and never waited on. Only a page (`show_file::is_page`) is shown: any other file goes by its path, and
//! a folder is never put behind an address for a PDF. Every answer carries a policy that keeps the page's own loads
//! on this address and gives it no origin of its own (`sandbox allow-scripts allow-forms`: it cannot read a file beside it
//! by `fetch`, and has no storage; its own script hears a form, which goes nowhere: `form-action 'none'`), and says the page's pictures, styles and scripts may be loaded (`Cross-Origin-Resource-Policy:
//! cross-origin`); a page can still send itself to another address (`location = …`).
//! Only a connection of the same account is answered (`yantrik_local_peer`), and none while the caller says the place
//! is shut (Private mode, the lock). The listener and every check of a file run on threads of their own, never the one
//! that draws.

use std::collections::VecDeque;
use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::show_file::{is_page, odd_name, would_run, FileFacts};

/// Asked for every file of a folder before it is given, with the file's real path: the caller's own rule for what a mind may name.
pub type MayServe = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

/// How many pages are kept: the answer to the mind says so.
pub const MAX_PAGES: usize = 16;
const MAX_CONNECTIONS: usize = 8;
const MAX_HEAD: usize = 8 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;
const HEAD_TIME: Duration = Duration::from_secs(10);
/// A write that makes no progress for this long ends the connection.
const STALL_TIME: Duration = Duration::from_secs(10);
/// One connection may take this long in all.
const TOTAL_TIME: Duration = Duration::from_secs(60);
/// How long showing a page waits for the check of its file.
const CHECK_TIME: Duration = Duration::from_secs(5);
const CHUNK: usize = 64 * 1024;

/// What every answer carries.
const POLICY: &[(&str, &str)] = &[
    ("Content-Security-Policy", "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; connect-src 'self'; frame-src 'self'; form-action 'none'; base-uri 'none'; sandbox allow-scripts allow-forms"),
    ("X-Content-Type-Options", "nosniff"),
    ("Referrer-Policy", "no-referrer"),
    ("Cross-Origin-Resource-Policy", "cross-origin"),
    ("X-DNS-Prefetch-Control", "off"),
    ("Cache-Control", "no-store"),
];

struct Page {
    token: String,
    folder: PathBuf,
    may: MayServe,
}

/// Whether the place answers nothing now (Private mode, the lock).
pub type Shut = Arc<dyn Fn() -> bool + Send + Sync>;

/// Who owns the other end of a connection, as `(peer, ours)`.
pub type OwnerOf = fn(SocketAddr, SocketAddr) -> Option<u32>;

/// How long a connection may take.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub head: Duration,
    pub stall: Duration,
    pub total: Duration,
}

struct Listening {
    port: u16,
    pages: Mutex<VecDeque<Page>>,
    busy: AtomicUsize,
    limits: Limits,
    owner: OwnerOf,
    shut: Arc<Mutex<Option<Shut>>>,
}

/// A place among the eight, given back when this is dropped: when a connection ends, and when its thread panics.
struct Busy(Arc<Listening>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The one small server of a shell.
pub struct PagePlace {
    limits: Limits,
    owner: OwnerOf,
    shut: Arc<Mutex<Option<Shut>>>,
    listening: Mutex<Option<Arc<Listening>>>,
}

/// The server of this shell, started by its first page.
pub fn shared() -> &'static PagePlace {
    static SHARED: std::sync::OnceLock<PagePlace> = std::sync::OnceLock::new();
    SHARED.get_or_init(PagePlace::new)
}

impl Default for Limits {
    fn default() -> Self {
        Limits { head: HEAD_TIME, stall: STALL_TIME, total: TOTAL_TIME }
    }
}

impl Default for PagePlace {
    fn default() -> Self {
        Self::new()
    }
}

impl PagePlace {
    pub fn new() -> Self {
        Self::with_head_time(HEAD_TIME)
    }

    /// As [`PagePlace::new`], waiting `head_time` for a request head.
    pub fn with_head_time(head_time: Duration) -> Self {
        Self::with_limits(Limits { head: head_time, ..Limits::default() })
    }

    /// As [`PagePlace::new`], with these limits.
    pub fn with_limits(limits: Limits) -> Self {
        PagePlace { limits, owner: yantrik_local_peer::uid_of, shut: Arc::new(Mutex::new(None)), listening: Mutex::new(None) }
    }

    /// As [`PagePlace::new`], asking `owner` who is on the other end of a connection.
    pub fn with_owner(self, owner: OwnerOf) -> Self {
        PagePlace { owner, ..self }
    }

    /// Answer nothing while `shut` says so: Private mode, or the lock.
    pub fn shut_when(&self, shut: Shut) {
        if let Ok(mut slot) = self.shut.lock() {
            *slot = Some(shut);
        }
    }

    /// The port it listens on, once a page has been shown.
    pub fn port(&self) -> Option<u16> {
        self.listening.lock().ok()?.as_ref().map(|l| l.port)
    }

    /// Show `name`, a file of `folder`: the address to open in the browser. Refused, with nothing listening for it,
    /// when it is not a page or is a file a request for it would be refused. The file is checked on a thread of
    /// its own, which this waits for a few seconds at most.
    pub fn show(&self, folder: &Path, name: &str, may: MayServe) -> Result<String, String> {
        if !is_page(name) {
            return Err(format!("`{name}` is not a web page, so it is not served; it opens by its path."));
        }
        let page_name = single_name(name).ok_or_else(|| format!("`{name}` is not a plain file name, so nothing was opened."))?;
        let (said, heard) = std::sync::mpsc::channel();
        let (asked, checked_may, checked_name) = (folder.to_path_buf(), may.clone(), page_name.clone());
        std::thread::Builder::new().name("page-place-check".into()).spawn(move || {
            let found = asked.canonicalize().map_err(|e| format!("the folder could not be read: {e}")).and_then(|folder| {
                open_below(&folder, std::slice::from_ref(&checked_name), &checked_may).map_err(|(_, why)| format!("{checked_name} cannot be shown: {why}.")).map(|_| folder)
            });
            let _ = said.send(found);
        }).map_err(|e| e.to_string())?;
        let folder = heard.recv_timeout(CHECK_TIME).map_err(|e| match e {
            RecvTimeoutError::Timeout => format!("{name} could not be read in time, so nothing was opened."),
            RecvTimeoutError::Disconnected => format!("{name} could not be checked, so nothing was opened."),
        })??;
        let token = random_token()?;
        let on = self.listen()?;
        let mut pages = on.pages.lock().map_err(|_| "the page list is unavailable".to_string())?;
        pages.push_back(Page { token: token.clone(), folder, may });
        while pages.len() > MAX_PAGES {
            pages.pop_front();
        }
        Ok(format!("http://127.0.0.1:{}/{token}/{}", on.port, encoded(&page_name)))
    }

    fn listen(&self) -> Result<Arc<Listening>, String> {
        let mut slot = self.listening.lock().map_err(|_| "the server is unavailable".to_string())?;
        if let Some(on) = slot.as_ref() {
            return Ok(on.clone());
        }
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).map_err(|e| format!("no local address to show a page on: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let on = Arc::new(Listening { port, pages: Mutex::new(VecDeque::new()), busy: AtomicUsize::new(0), limits: self.limits, owner: self.owner, shut: self.shut.clone() });
        let for_thread = on.clone();
        std::thread::Builder::new().name("page-place".into()).spawn(move || accept(listener, for_thread)).map_err(|e| e.to_string())?;
        *slot = Some(on.clone());
        Ok(on)
    }
}

impl Listening {
    /// Private mode or the lock, as the caller says now.
    fn is_shut(&self) -> bool {
        self.shut.lock().ok().and_then(|slot| slot.clone()).is_some_and(|shut| shut())
    }
}

/// Whether this connection is to be answered at all: from this account, and while the place is not shut.
fn welcome(stream: &TcpStream, on: &Listening) -> bool {
    if on.is_shut() {
        return false;
    }
    let (Ok(peer), Ok(ours)) = (stream.peer_addr(), stream.local_addr()) else { return false };
    // SAFETY: getuid cannot fail.
    (on.owner)(peer, ours) == Some(unsafe { libc::getuid() })
}

fn accept(listener: TcpListener, on: Arc<Listening>) {
    for stream in listener.incoming().flatten() {
        let started = Instant::now();
        if !welcome(&stream, &on) {
            continue;
        }
        let before = on.busy.fetch_add(1, Ordering::SeqCst);
        let place = Busy(on.clone());
        if before >= MAX_CONNECTIONS {
            let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
            let _ = reply(&stream, 503, "busy");
            continue;
        }
        let task = on.clone();
        // A failed spawn drops the closure, and the place with it.
        let _ = std::thread::Builder::new().name("page-place-conn".into()).spawn(move || {
            let _place = place;
            serve(&stream, &task, started);
        });
    }
}

/// Read the head of the request: up to 8 KB and `head_time` in all.
fn read_head(mut stream: &TcpStream, wait: Duration) -> Result<String, u16> {
    let end = Instant::now() + wait;
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        if let Some(at) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            return if at > MAX_HEAD { Err(431) } else { String::from_utf8(bytes[..at].to_vec()).map_err(|_| 400) };
        }
        if bytes.len() > MAX_HEAD {
            return Err(431);
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            return Err(408);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(400),
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(_) => return Err(408),
        }
    }
}

fn serve(stream: &TcpStream, on: &Listening, started: Instant) {
    let _ = stream.set_write_timeout(Some(on.limits.stall));
    let head = match read_head(stream, on.limits.head) {
        Ok(head) => head,
        Err(code) => return drop(reply(stream, code, "bad request")),
    };
    // It may have been shut while the request was on its way.
    if on.is_shut() {
        return;
    }
    let _ = match answer(&head, on) {
        Ok((file, size, kind, send_body)) => send_file(stream, file, (size, kind, send_body), (on.limits, started)),
        Err((code, why)) => reply(stream, code, &why),
    };
}

type Found = (File, u64, &'static str, bool);

fn answer(head: &str, on: &Listening) -> Result<Found, (u16, String)> {
    let mut lines = head.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (request.next().unwrap_or_default(), request.next().unwrap_or_default());
    let hosts: Vec<&str> = lines.filter_map(|l| l.split_once(':')).filter(|(k, _)| k.trim().eq_ignore_ascii_case("host")).map(|(_, v)| v.trim()).collect();
    if hosts != [format!("127.0.0.1:{}", on.port)] {
        return Err((421, "wrong host".into()));
    }
    let send_body = match method {
        "GET" => true,
        "HEAD" => false,
        _ => return Err((405, "only GET and HEAD".into())),
    };
    let path = target.split(['?', '#']).next().unwrap_or_default();
    let decoded = decoded(path).ok_or((400, "bad address".to_string()))?;
    let mut parts = decoded.strip_prefix('/').ok_or((400, "bad address".to_string()))?.split('/');
    let token = parts.next().unwrap_or_default();
    let rest: Vec<String> = parts.map(str::to_string).collect();
    if rest.is_empty() || rest.iter().any(|p| single_name(p).is_none()) {
        return Err((404, "not found".into()));
    }
    let (folder, may) = {
        let pages = on.pages.lock().map_err(|_| (503, "unavailable".to_string()))?;
        let page = pages.iter().find(|p| p.token == token).ok_or((404, "not found".to_string()))?;
        (page.folder.clone(), page.may.clone())
    };
    let (file, size, kind) = open_below(&folder, &rest, &may)?;
    Ok((file, size, kind, send_body))
}

/// A name that is one plain component: not empty, not `.` or `..`, not hidden, no separator or NUL.
fn single_name(name: &str) -> Option<String> {
    let bad = name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', '\0']) || odd_name(name).is_some();
    (!bad).then(|| name.to_string())
}

/// Open the file `parts` below `folder` and judge it by what was opened.
fn open_below(folder: &Path, parts: &[String], may: &MayServe) -> Result<(File, u64, &'static str), (u16, String)> {
    let wanted: PathBuf = parts.iter().fold(folder.to_path_buf(), |p, part| p.join(part));
    // Not blocking: a named pipe is opened at once, and then seen not to be a regular file.
    let file = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(&wanted).map_err(|_| (404, "not found".to_string()))?;
    let meta = file.metadata().map_err(|_| (404, "not found".to_string()))?;
    let name = parts.last().map(String::as_str).unwrap_or_default();
    let facts = FileFacts { regular: meta.is_file(), executable: meta.permissions().mode() & 0o111 != 0, linked: meta.nlink() > 1 };
    if !facts.regular {
        return Err((404, "not found".into()));
    }
    if would_run(name, facts) || facts.linked {
        return Err((403, "not given: it runs, or has a second name".into()));
    }
    let real = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).or_else(|_| wanted.canonicalize()).map_err(|_| (404, "not found".to_string()))?;
    let inside = real.strip_prefix(folder).map_err(|_| (403, "not given: it is outside the folder".to_string()))?;
    if inside.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err((403, "not given: a hidden name".into()));
    }
    if meta.len() > MAX_FILE {
        return Err((413, "too large".into()));
    }
    may(&real).map_err(|why| (403, why))?;
    Ok((file, meta.len(), content_type(name)))
}

fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" | "xhtml" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "xml" => "application/xml",
        "txt" | "md" | "csv" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        421 => "Misdirected Request",
        431 => "Request Header Fields Too Large",
        _ => "Service Unavailable",
    }
}

fn head_of(code: u16, kind: &str, length: usize, extra: &[(&str, &str)]) -> String {
    let mut head = format!("HTTP/1.1 {code} {}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n", status_text(code));
    for (k, v) in POLICY.iter().chain(extra) {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head + "\r\n"
}

/// A short answer in words; it carries the policy like every other.
fn reply(mut stream: &TcpStream, code: u16, why: &str) -> std::io::Result<()> {
    let allow: &[(&str, &str)] = if code == 405 { &[("Allow", "GET, HEAD")] } else { &[] };
    stream.write_all(head_of(code, "text/plain; charset=utf-8", why.len(), allow).as_bytes())?;
    stream.write_all(why.as_bytes())
}

/// The file, a piece at a time: no piece may take longer than the stall limit, and the whole no longer than the total.
fn send_file(mut stream: &TcpStream, mut file: File, (size, kind, send_body): (u64, &str, bool), (limits, started): (Limits, Instant)) -> std::io::Result<()> {
    let end = started + limits.total;
    let wait = || {
        let left = end.saturating_duration_since(Instant::now());
        (!left.is_zero()).then(|| left.min(limits.stall)).ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut))
    };
    stream.set_write_timeout(Some(wait()?))?;
    stream.write_all(head_of(200, kind, size as usize, &[]).as_bytes())?;
    let (mut left, mut buf) = (if send_body { size } else { 0 }, vec![0u8; CHUNK]);
    while left > 0 {
        stream.set_write_timeout(Some(wait()?))?;
        let n = file.read(&mut buf[..left.min(CHUNK as u64) as usize])?;
        if n == 0 {
            break;
        }
        stream.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

/// The path with its `%xx` taken out; `None` for a bad one or one holding NUL.
fn decoded(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    (!text.contains('\0')).then_some(text)
}

fn encoded(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02x}") }).collect()
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| format!("no random address could be made: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
#[path = "page_place_tests.rs"]
mod tests;
