//! The seam between the adapter and a mail server: what a sync needs, and nothing it could act
//! with. A fake of [`MailSource`] stands in for IMAP in tests; [`ImapConnector`] is the real one.
//! Everything here only reads, and with PEEK, so a mail stays unread. A sync asks for headers alone; a
//! body is asked for by [`MailSource::raw`] and nothing else.

use super::paging::{page_below, page_between, Fetched, Reader};
use crate::accounts::Account;

pub const SUBJECT_CAP: usize = 300;

/// One message's headers, as a source reports them.
#[derive(Clone, Debug, Default)]
pub struct Header {
    pub uid: u32,
    pub message_id: String,
    pub thread_key: String,
    /// Bare, lower-cased.
    pub from: String,
    /// How many mailboxes the From header names. Only a message with exactly one can be vouched for.
    pub from_count: usize,
    /// How many `From` fields the message has. An empty second one still counts.
    pub from_fields: usize,
    /// A `From` that is a group (`name: a@x, b@y;`) is not one mailbox.
    pub from_group: bool,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub internal_date: i64,
    pub size: u32,
    pub flags: String,
    /// Every `Authentication-Results` value in the message, top first. Only the first is read.
    pub auth_results: Vec<String>,
    /// The top `Authentication-Results` header sits above every `Received` header, and there is
    /// a `Received` header.
    pub auth_above_received: bool,
    /// The `by` host of the first (top) `Received` header, `None` when absent or unreadable.
    pub received_by: Option<String>,
    /// The date of that `Received` line as a UTC instant, `None` when absent or unparseable.
    pub received_at: Option<i64>,
    pub list_mail: bool,
    pub has_attachments: bool,
}

impl Header {
    /// One `From` field naming one mailbox: the only message a sender can be vouched for on.
    pub fn single_sender(&self) -> bool {
        self.from_count == 1 && self.from_fields == 1 && !self.from_group
    }
}

pub struct Selected {
    pub uidvalidity: u32,
    pub uid_next: u32,
}

pub trait MailSource {
    fn select(&mut self, mailbox: &str) -> Result<Selected, String>;
    /// Headers whose UID is in `first..=last` in the selected mailbox.
    fn uid_range(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String>;
    /// The newest `count` messages of the selected mailbox.
    fn newest(&mut self, count: u32) -> Result<Vec<Header>, String>;
    /// Up to `count` of the messages with a UID below `uid`, the highest first. Empty when there
    /// are none (UID 1 has been passed).
    fn before(&mut self, uid: u32, count: u32) -> Result<Vec<Header>, String>;
    /// The Sent mailbox's name, when the account has one.
    fn sent_mailbox(&mut self) -> Result<Option<String>, String>;
    /// The first `most` bytes of one message of the selected mailbox; none when it is not there.
    fn raw(&mut self, uid: u32, most: u32) -> Result<Option<Vec<u8>>, String>;
}

pub trait Connector: Send + Sync {
    fn open(&self, account: &Account) -> Result<Box<dyn MailSource>, String>;
}

fn bare(id: &str) -> String {
    id.trim().trim_start_matches('<').trim_end_matches('>').trim().to_string()
}

/// The mailboxes a header value names, and whether any of them came as a group.
fn addresses(value: &str) -> (Vec<String>, bool) {
    let (mut out, mut group) = (Vec::new(), false);
    if let Ok(list) = mailparse::addrparse(value) {
        for a in list.iter() {
            match a {
                mailparse::MailAddr::Single(i) => out.push(i.addr.to_ascii_lowercase()),
                mailparse::MailAddr::Group(g) => {
                    group = true;
                    out.extend(g.addrs.iter().map(|i| i.addr.to_ascii_lowercase()));
                }
            }
        }
    }
    (out, group)
}

/// A complete RFC 5322 date and time with an explicit zone, as a UTC instant. A missing zone, a
/// day that does not exist or a time out of range is `None`: `mailparse::dateparse` is more
/// forgiving than rule 4 allows. Comments are already removed.
pub(super) fn strict_date(text: &str) -> Option<i64> {
    // Everything below slices by byte position, so only ASCII is read at all.
    if !text.is_ascii() {
        return None;
    }
    let mut tokens: Vec<&str> = text.split_whitespace().collect();
    // A weekday, when there is one, is one of the seven names and must be that date's own.
    let mut weekday = None;
    if tokens.first().is_some_and(|t| t.ends_with(',')) {
        // Exactly one comma: `Sun,,` is not a weekday.
        let name = tokens.remove(0).strip_suffix(',')?;
        let days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
        weekday = Some(days.iter().position(|d| name.eq_ignore_ascii_case(d))?);
    }
    let [day, month, year, time, zone] = tokens[..] else { return None };
    let num = |t: &str, max_len: usize| -> Option<u32> {
        (!t.is_empty() && t.len() <= max_len && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok())?
    };
    let months = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let month = months.iter().position(|m| month.eq_ignore_ascii_case(m))? as u32 + 1;
    let mut clock = time.split(':');
    // Hour, minute and second are two digits each.
    let two = |t: &str| if t.len() == 2 { num(t, 2) } else { None };
    let (h, m) = (two(clock.next()?)?, two(clock.next()?)?);
    let sec = match clock.next() {
        Some(s) => two(s)?,
        None => 0,
    };
    if clock.next().is_some() || year.len() != 4 {
        return None;
    }
    let offset: i64 = match zone.to_ascii_uppercase().as_str() {
        "UT" | "GMT" => 0,
        "EST" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CST" => -6 * 3600,
        "CDT" => -5 * 3600,
        "MST" => -7 * 3600,
        "MDT" => -6 * 3600,
        "PST" => -8 * 3600,
        "PDT" => -7 * 3600,
        z if z.len() == 5 && (z.starts_with('+') || z.starts_with('-')) => {
            let (zh, zm) = (num(&z[1..3], 2)?, num(&z[3..5], 2)?);
            if zh > 23 || zm > 59 {
                return None;
            }
            let secs = (zh * 3600 + zm * 60) as i64;
            if z.starts_with('-') { -secs } else { secs }
        }
        _ => return None,
    };
    let date = chrono::NaiveDate::from_ymd_opt(num(year, 4)? as i32, month, num(day, 2)?)?;
    // The weekday of the date as written, in its own zone, before the conversion to UTC.
    if weekday.is_some_and(|w| chrono::Datelike::weekday(&date).num_days_from_monday() as usize != w) {
        return None;
    }
    let at = date.and_hms_opt(h, m, sec)?;
    Some(at.and_utc().timestamp() - offset)
}

/// The `by` host and the date of one `Received` value. Comments are dropped first.
///
/// The `by` host is the first token `by`, and the `from` clause in front of it holds the sender's
/// own HELO name. A HELO of `by` shifts the read so that the host no longer equals the server id:
/// the sender's own mail becomes `unknown`. It cannot produce a `pass`.
fn received_facts(value: &str) -> (Option<String>, Option<i64>) {
    let clean = super::auth::strip_quoted(value);
    let (body, date) = match clean.rsplit_once(';') {
        Some((b, d)) => (b, strict_date(d)),
        None => (clean.as_str(), None),
    };
    let mut tokens = body.split_whitespace();
    let by = tokens.find(|t| t.eq_ignore_ascii_case("by")).and_then(|_| tokens.next()).map(str::to_string);
    (by, date)
}

/// Read the header block of one message. Never fails: a block that does not parse is still a
/// message, with the envelope (UID, flags, date, size) and empty parsed fields: no sender, so it
/// cannot be vouched for.
pub fn parse_headers(uid: u32, flags: String, internal_date: i64, size: u32, raw: &[u8]) -> Header {
    // Unreadable block: no headers, by design (see above).
    let headers = mailparse::parse_headers(raw).map(|(h, _)| h).unwrap_or_default();
    let first = |name: &str| {
        headers.iter().find(|h| h.get_key_ref().eq_ignore_ascii_case(name)).map(|h| h.get_value())
    };
    let all = |name: &str| -> Vec<String> {
        headers.iter().filter(|h| h.get_key_ref().eq_ignore_ascii_case(name)).map(|h| h.get_value()).collect()
    };
    // An absent header is an empty value below: that is what absent means, not a read failure.
    let message_id = first("Message-ID").map(|v| bare(&v)).unwrap_or_default();
    let thread_key = first("References")
        .and_then(|v| v.split_whitespace().next().map(bare))
        .or_else(|| first("In-Reply-To").map(|v| bare(&v)).filter(|v| !v.is_empty()))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| message_id.clone());
    // Order matters: the provider's result counts only above the first `Received`.
    let position = |name: &str| headers.iter().position(|h| h.get_key_ref().eq_ignore_ascii_case(name));
    let (ar, rx) = (position("Authentication-Results"), position("Received"));
    let auth_above_received = matches!((ar, rx), (Some(a), Some(r)) if a < r);
    let (received_by, received_at) = first("Received").map(|v| received_facts(&v)).unwrap_or((None, None));
    // Every From field counts: two fields with one mailbox each are two senders, not one.
    let from_parsed: Vec<(Vec<String>, bool)> = all("From").iter().map(|v| addresses(v)).collect();
    let from: Vec<String> = from_parsed.iter().flat_map(|(a, _)| a.clone()).collect();
    let content_type = first("Content-Type").unwrap_or_default().to_ascii_lowercase();
    let precedence = first("Precedence").unwrap_or_default().trim().to_ascii_lowercase();
    Header {
        uid,
        message_id,
        thread_key,
        from: from.first().cloned().unwrap_or_default(),
        from_count: from.len(),
        from_fields: all("From").len(),
        from_group: from_parsed.iter().any(|(_, g)| *g),
        to: all("To").iter().flat_map(|v| addresses(v).0).collect(),
        cc: all("Cc").iter().flat_map(|v| addresses(v).0).collect(),
        subject: first("Subject").unwrap_or_default().chars().take(SUBJECT_CAP).collect(),
        internal_date,
        size,
        flags,
        auth_results: all("Authentication-Results"),
        auth_above_received,
        received_by,
        received_at,
        list_mail: first("List-Id").is_some()
            || first("List-Unsubscribe").is_some()
            || precedence == "bulk"
            || precedence == "list",
        has_attachments: content_type.starts_with("multipart/mixed") || content_type.starts_with("multipart/report"),
    }
}

// ── The real source ──────────────────────────────────────────────────

type Session = imap::Session<native_tls::TlsStream<std::net::TcpStream>>;

pub struct ImapConnector;

impl Connector for ImapConnector {
    fn open(&self, account: &Account) -> Result<Box<dyn MailSource>, String> {
        let session = crate::imap_connect(account).map_err(|e| e.message)?;
        Ok(Box::new(ImapSource { session, uid_next: 0 }))
    }
}

struct ImapSource {
    session: Session,
    uid_next: u32,
}

const QUERY: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER])";

/// One server record. It is a message only with its UID, header block, internal date and size; a
/// partial one (a flag update the server volunteers) is kept as a UID with no header.
fn fetched_of<'a>(fetched: impl Iterator<Item = &'a imap::types::Fetch>) -> Vec<Fetched> {
    fetched
        .filter_map(|m| {
            // No UID: it cannot be matched to anything listed, so a listed UID it might have been
            // is missing and the page fails; nothing is guessed.
            let uid = m.uid?;
            let flags = m.flags().iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(" ");
            Some(record(uid, flags, m.header(), m.internal_date().map(|d| d.timestamp()), m.size))
        })
        .collect()
}

/// A record is a message when the server sent its header block, internal date and size. A block
/// that does not parse is still a message (empty fields, unvouchable). Anything not sent is a UID
/// with no header, which a listed UID cannot be satisfied by.
pub fn record(uid: u32, flags: String, header: Option<&[u8]>, date: Option<i64>, size: Option<u32>) -> Fetched {
    let header = match (header, date, size) {
        (Some(raw), Some(date), Some(size)) => Some(parse_headers(uid, flags, date, size, raw)),
        _ => None,
    };
    Fetched { uid, header }
}

impl MailSource for ImapSource {
    fn select(&mut self, mailbox: &str) -> Result<Selected, String> {
        let m = self.session.select(mailbox).map_err(|e| format!("IMAP SELECT failed: {e}"))?;
        match (m.uid_validity, m.uid_next) {
            (Some(uidvalidity), Some(uid_next)) => {
                self.uid_next = uid_next;
                Ok(Selected { uidvalidity, uid_next })
            }
            _ => Err("the server did not report UIDVALIDITY and UIDNEXT".to_string()),
        }
    }

    fn uid_range(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String> {
        page_between(self, first, last)
    }

    fn newest(&mut self, count: u32) -> Result<Vec<Header>, String> {
        let uid_next = self.uid_next;
        page_below(self, uid_next, count)
    }

    fn before(&mut self, uid: u32, count: u32) -> Result<Vec<Header>, String> {
        page_below(self, uid, count)
    }

    fn sent_mailbox(&mut self) -> Result<Option<String>, String> {
        let names = self.session.list(Some(""), Some("*")).map_err(|e| format!("IMAP LIST failed: {e}"))?;
        let special = names.iter().find(|n| {
            n.attributes().iter().any(|a| matches!(a, imap::types::NameAttribute::Custom(c) if c.eq_ignore_ascii_case("\\Sent")))
        });
        if let Some(n) = special {
            return Ok(Some(n.name().to_string()));
        }
        for guess in ["Sent", "Sent Items", "Sent Messages", "[Gmail]/Sent Mail", "INBOX.Sent"] {
            if let Some(n) = names.iter().find(|n| n.name().eq_ignore_ascii_case(guess)) {
                return Ok(Some(n.name().to_string()));
            }
        }
        Ok(None)
    }

    fn raw(&mut self, uid: u32, most: u32) -> Result<Option<Vec<u8>>, String> {
        let got = self.session.uid_fetch(uid.to_string(), format!("(UID BODY.PEEK[]<0.{most}>)")).map_err(|e| format!("IMAP FETCH failed: {e}"))?;
        // The server may volunteer records for others: only this one's counts.
        Ok(got.iter().find(|m| m.uid == Some(uid)).and_then(|m| m.body()).map(|b| b[..b.len().min(most as usize)].to_vec()))
    }
}

impl Reader for ImapSource {
    fn uids_between(&mut self, first: u32, last: u32) -> Result<Vec<u32>, String> {
        let found = self.session.uid_search(format!("UID {first}:{last}")).map_err(|e| format!("IMAP SEARCH failed: {e}"))?;
        Ok(found.into_iter().collect())
    }
    fn fetch(&mut self, first: u32, last: u32) -> Result<Vec<Fetched>, String> {
        let fetched = self.session.uid_fetch(format!("{first}:{last}"), QUERY).map_err(|e| format!("IMAP FETCH failed: {e}"))?;
        Ok(fetched_of(fetched.iter()))
    }
}

impl Drop for ImapSource {
    fn drop(&mut self) {
        // Closing a connection that is going away anyway: nothing to do if the server is gone.
        let _ = self.session.logout();
    }
}
