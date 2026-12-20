//! The seam between the adapter and a mail server: what a sync needs, and nothing it could act
//! with. A fake of [`MailSource`] stands in for IMAP in tests; [`ImapConnector`] is the real one.
//! Everything here only reads: headers are fetched with PEEK, and no body is ever requested.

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
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub internal_date: i64,
    pub size: u32,
    pub flags: String,
    /// Every `Authentication-Results` value in the message, top first.
    pub auth_results: Vec<String>,
    pub list_mail: bool,
    pub has_attachments: bool,
}

impl Header {
    /// One `From` field naming one mailbox: the only message a sender can be vouched for on.
    pub fn single_sender(&self) -> bool {
        self.from_count == 1 && self.from_fields == 1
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
}

pub trait Connector: Send + Sync {
    fn open(&self, account: &Account) -> Result<Box<dyn MailSource>, String>;
}

fn bare(id: &str) -> String {
    id.trim().trim_start_matches('<').trim_end_matches('>').trim().to_string()
}

fn addresses(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(list) = mailparse::addrparse(value) {
        for a in list.iter() {
            match a {
                mailparse::MailAddr::Single(i) => out.push(i.addr.to_ascii_lowercase()),
                mailparse::MailAddr::Group(g) => out.extend(g.addrs.iter().map(|i| i.addr.to_ascii_lowercase())),
            }
        }
    }
    out
}

/// Read the header block of one message. Never fails: a header that cannot be read is absent.
pub fn parse_headers(uid: u32, flags: String, internal_date: i64, size: u32, raw: &[u8]) -> Header {
    let (headers, _) = mailparse::parse_headers(raw).unwrap_or((Vec::new(), 0));
    let first = |name: &str| {
        headers.iter().find(|h| h.get_key_ref().eq_ignore_ascii_case(name)).map(|h| h.get_value())
    };
    let all = |name: &str| -> Vec<String> {
        headers.iter().filter(|h| h.get_key_ref().eq_ignore_ascii_case(name)).map(|h| h.get_value()).collect()
    };
    let message_id = first("Message-ID").map(|v| bare(&v)).unwrap_or_default();
    let thread_key = first("References")
        .and_then(|v| v.split_whitespace().next().map(bare))
        .or_else(|| first("In-Reply-To").map(|v| bare(&v)).filter(|v| !v.is_empty()))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| message_id.clone());
    // Every From field counts: two fields with one mailbox each are two senders, not one.
    let from: Vec<String> = all("From").iter().flat_map(|v| addresses(v)).collect();
    let content_type = first("Content-Type").unwrap_or_default().to_ascii_lowercase();
    let precedence = first("Precedence").unwrap_or_default().trim().to_ascii_lowercase();
    Header {
        uid,
        message_id,
        thread_key,
        from: from.first().cloned().unwrap_or_default(),
        from_count: from.len(),
        from_fields: all("From").len(),
        to: all("To").iter().flat_map(|v| addresses(v)).collect(),
        cc: all("Cc").iter().flat_map(|v| addresses(v)).collect(),
        subject: first("Subject").unwrap_or_default().chars().take(SUBJECT_CAP).collect(),
        internal_date,
        size,
        flags,
        auth_results: all("Authentication-Results"),
        list_mail: first("List-Id").is_some()
            || first("List-Unsubscribe").is_some()
            || precedence == "bulk"
            || precedence == "list",
        has_attachments: content_type.starts_with("multipart/mixed") || content_type.starts_with("multipart/report"),
    }
}

/// What the descending scan needs from a server, and nothing more: which UIDs lie below a number,
/// and the headers of a UID range. Tested over a fake; `ImapSource` is the real one.
pub trait Reader {
    /// Every UID below `uid`. An error is an error: it is never an empty answer.
    fn uids_below(&mut self, uid: u32) -> Result<Vec<u32>, String>;
    fn headers(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String>;
}

/// One page of the descending scan: the `count` highest UIDs below `uid`, as headers. They are
/// neighbours in the mailbox, so one range read returns them and nothing else. Empty means the
/// server confirmed nothing lies lower.
pub fn page_below(r: &mut dyn Reader, uid: u32, count: u32) -> Result<Vec<Header>, String> {
    if uid <= 1 || count == 0 {
        return Ok(Vec::new());
    }
    let mut lower: Vec<u32> = r.uids_below(uid)?.into_iter().filter(|u| *u < uid).collect();
    lower.sort_unstable_by(|a, b| b.cmp(a));
    lower.dedup();
    lower.truncate(count as usize);
    let (Some(&high), Some(&low)) = (lower.first(), lower.last()) else { return Ok(Vec::new()) };
    let mut headers = r.headers(low, high)?;
    headers.retain(|h| lower.contains(&h.uid));
    // Every UID the search named must have come back. A page that lost some (expunged between the
    // search and the fetch, or a record that was incomplete) is not "nothing lower": the call
    // fails and the next one searches again.
    if lower.iter().any(|u| !headers.iter().any(|h| h.uid == *u)) {
        return Err("the mailbox changed while a page was being read; it will be read again".to_string());
    }
    headers.sort_by_key(|h| std::cmp::Reverse(h.uid));
    headers.truncate(count as usize);
    Ok(headers)
}

// ── The real source ──────────────────────────────────────────────────

type Session = imap::Session<native_tls::TlsStream<std::net::TcpStream>>;

pub struct ImapConnector;

impl Connector for ImapConnector {
    fn open(&self, account: &Account) -> Result<Box<dyn MailSource>, String> {
        let session = crate::imap_connect(account).map_err(|e| e.message)?;
        Ok(Box::new(ImapSource { session, exists: 0 }))
    }
}

struct ImapSource {
    session: Session,
    exists: u32,
}

const QUERY: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER])";

fn headers_of<'a>(fetched: impl Iterator<Item = &'a imap::types::Fetch>) -> Vec<Header> {
    fetched
        .filter_map(|m| {
            let uid = m.uid?;
            let flags = m.flags().iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(" ");
            let date = m.internal_date().map(|d| d.timestamp()).unwrap_or(0);
            Some(parse_headers(uid, flags, date, m.size.unwrap_or(0), m.header()?))
        })
        .collect()
}

impl MailSource for ImapSource {
    fn select(&mut self, mailbox: &str) -> Result<Selected, String> {
        let m = self.session.select(mailbox).map_err(|e| format!("IMAP SELECT failed: {e}"))?;
        self.exists = m.exists;
        match (m.uid_validity, m.uid_next) {
            (Some(uidvalidity), Some(uid_next)) => Ok(Selected { uidvalidity, uid_next }),
            _ => Err("the server did not report UIDVALIDITY and UIDNEXT".to_string()),
        }
    }

    fn uid_range(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String> {
        let fetched = self.session.uid_fetch(format!("{first}:{last}"), QUERY).map_err(|e| format!("IMAP FETCH failed: {e}"))?;
        Ok(headers_of(fetched.iter()))
    }

    fn newest(&mut self, count: u32) -> Result<Vec<Header>, String> {
        if self.exists == 0 || count == 0 {
            return Ok(Vec::new());
        }
        let start = self.exists.saturating_sub(count - 1).max(1);
        let fetched = self.session.fetch(format!("{start}:{}", self.exists), QUERY).map_err(|e| format!("IMAP FETCH failed: {e}"))?;
        Ok(headers_of(fetched.iter()))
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
}

impl Reader for ImapSource {
    fn uids_below(&mut self, uid: u32) -> Result<Vec<u32>, String> {
        let found = self.session.uid_search(format!("UID 1:{}", uid - 1)).map_err(|e| format!("IMAP SEARCH failed: {e}"))?;
        Ok(found.into_iter().collect())
    }
    fn headers(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String> {
        self.uid_range(first, last)
    }
}

impl Drop for ImapSource {
    fn drop(&mut self) {
        let _ = self.session.logout();
    }
}
