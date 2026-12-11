//! A mail server on this machine's loopback, for tests (#1348 a). Never a real mailbox.
//!
//! One small SMTP server that keeps what it is handed, and one small IMAP server that answers
//! the handshake and lists nothing (later steps teach it mail). It listens on `127.0.0.1` only:
//! a free port by default, or the fixed one named in `YOS_LOOPBACK_MAIL_PORT` (what the machine
//! check on the test VM sets, so a run outside the test binary can aim at it). No TLS, no
//! credentials, no outside reach.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// One message the server accepted.
#[derive(Clone, Debug)]
pub struct Received {
    /// `MAIL FROM`, the envelope sender.
    pub from: String,
    /// Every `RCPT TO`: the envelope, which is where Bcc people are and no header says so.
    pub rcpts: Vec<String>,
    /// The message as it came over the wire, headers and body.
    pub data: String,
}

/// How the loopback SMTP server treats STARTTLS.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Starttls {
    /// It does not offer it (the default): plain text only.
    NotOffered,
    /// It offers it and the handshake never succeeds: what a failed handshake looks like. A client
    /// that falls back to plain text after this would send its login in the clear.
    Broken,
}

/// A running loopback SMTP server. Dropping it does not stop the thread; the process ends it.
pub struct Smtp {
    pub port: u16,
    inbox: Arc<Mutex<Vec<Received>>>,
    logins: Arc<Mutex<Vec<String>>>,
}

impl Smtp {
    pub fn start() -> Smtp {
        Smtp::start_with(Starttls::NotOffered)
    }

    pub fn start_with(starttls: Starttls) -> Smtp {
        let listener = bind("YOS_LOOPBACK_MAIL_PORT");
        let port = listener.local_addr().unwrap().port();
        let inbox = Arc::new(Mutex::new(Vec::new()));
        let logins = Arc::new(Mutex::new(Vec::new()));
        let (kept, seen) = (inbox.clone(), logins.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (kept, seen) = (kept.clone(), seen.clone());
                std::thread::spawn(move || {
                    let _ = serve_smtp(stream, kept, seen, starttls);
                });
            }
        });
        Smtp { port, inbox, logins }
    }

    /// Every login made, as `user` (the password is not kept). The server accepts any credentials
    /// (AUTH PLAIN or LOGIN) so a test can assert that the login was made, and by whom.
    pub fn logins(&self) -> Vec<String> {
        self.logins.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Everything accepted so far.
    pub fn received(&self) -> Vec<Received> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn bind(fixed_port_var: &str) -> TcpListener {
    let port = std::env::var(fixed_port_var).ok().and_then(|p| p.parse::<u16>().ok()).unwrap_or(0);
    TcpListener::bind(("127.0.0.1", port)).expect("a loopback port")
}

fn serve_smtp(stream: TcpStream, inbox: Arc<Mutex<Vec<Received>>>, logins: Arc<Mutex<Vec<String>>>, starttls: Starttls) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    let mut lines = BufReader::new(stream).lines();
    out.write_all(b"220 loopback ESMTP\r\n")?;
    let (mut from, mut rcpts) = (String::new(), Vec::<String>::new());
    while let Some(line) = lines.next() {
        let line = line?;
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            if starttls == Starttls::Broken {
                out.write_all(b"250-loopback\r\n250-STARTTLS\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n")?;
            } else {
                out.write_all(b"250-loopback\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME\r\n")?;
            }
        } else if upper == "STARTTLS" {
            // Say go ahead, then speak no TLS: the client's handshake fails.
            out.write_all(b"220 ready to start TLS\r\nnot a TLS server\r\n")?;
            return Ok(());
        } else if upper.starts_with("AUTH PLAIN") {
            // `AUTH PLAIN <base64 of \0user\0password>`, or the response on the next line.
            let initial = match line.split_whitespace().nth(2) {
                Some(b64) => b64.to_string(),
                None => {
                    out.write_all(b"334 \r\n")?;
                    lines.next().transpose()?.unwrap_or_default()
                }
            };
            logins.lock().unwrap_or_else(|e| e.into_inner()).push(plain_user(&initial));
            out.write_all(b"235 ok\r\n")?;
        } else if upper.starts_with("AUTH LOGIN") {
            out.write_all(b"334 VXNlcm5hbWU6\r\n")?;
            let user = lines.next().transpose()?.unwrap_or_default();
            out.write_all(b"334 UGFzc3dvcmQ6\r\n")?;
            let _password = lines.next().transpose()?;
            logins.lock().unwrap_or_else(|e| e.into_inner()).push(unbase64(&user));
            out.write_all(b"235 ok\r\n")?;
        } else if upper.starts_with("MAIL FROM:") {
            from = angle(&line);
            rcpts.clear();
            out.write_all(b"250 ok\r\n")?;
        } else if upper.starts_with("RCPT TO:") {
            rcpts.push(angle(&line));
            out.write_all(b"250 ok\r\n")?;
        } else if upper == "DATA" {
            out.write_all(b"354 go on\r\n")?;
            let mut data = String::new();
            for line in lines.by_ref() {
                let line = line?;
                if line == "." {
                    break;
                }
                // Dot-stuffing: a leading dot was doubled on the wire.
                data.push_str(if line.starts_with("..") { &line[1..] } else { &line });
                data.push_str("\r\n");
            }
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(Received {
                from: from.clone(),
                rcpts: std::mem::take(&mut rcpts),
                data,
            });
            out.write_all(b"250 queued\r\n")?;
        } else if upper == "QUIT" {
            out.write_all(b"221 bye\r\n")?;
            return Ok(());
        } else {
            out.write_all(b"250 ok\r\n")?;
        }
    }
    Ok(())
}

/// Standard base64, decoded to text (what a test server needs and no more).
fn unbase64(text: &str) -> String {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let (mut bytes, mut bits, mut have) = (Vec::new(), 0u32, 0);
    for c in text.bytes().filter_map(value) {
        bits = (bits << 6) | c as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            bytes.push((bits >> have) as u8);
            bits &= (1 << have) - 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The user of an `AUTH PLAIN` response: `\0user\0password`.
fn plain_user(b64: &str) -> String {
    unbase64(b64).split('\0').nth(1).unwrap_or_default().to_string()
}

/// The address inside `<...>` of an SMTP command.
fn angle(line: &str) -> String {
    line.split_once('<').and_then(|(_, rest)| rest.split_once('>')).map(|(a, _)| a.to_string()).unwrap_or_default()
}

/// A running loopback IMAP server that answers the handshake and has an empty INBOX.
pub struct Imap {
    pub port: u16,
}

impl Imap {
    pub fn start() -> Imap {
        let listener = bind("YOS_LOOPBACK_IMAP_PORT");
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let _ = serve_imap(stream);
                });
            }
        });
        Imap { port }
    }
}

fn serve_imap(stream: TcpStream) -> std::io::Result<()> {
    let mut out = stream.try_clone()?;
    out.write_all(b"* OK loopback IMAP ready\r\n")?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        let mut words = line.splitn(3, ' ');
        let (tag, command) = (words.next().unwrap_or("*"), words.next().unwrap_or("").to_ascii_uppercase());
        match command.as_str() {
            "CAPABILITY" => write!(out, "* CAPABILITY IMAP4rev1\r\n{tag} OK done\r\n")?,
            "LOGIN" => write!(out, "{tag} OK logged in\r\n")?,
            "LIST" => write!(out, "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n{tag} OK done\r\n")?,
            "SELECT" | "EXAMINE" => write!(out, "* 0 EXISTS\r\n* 0 RECENT\r\n{tag} OK [READ-WRITE] selected\r\n")?,
            "LOGOUT" => {
                write!(out, "* BYE\r\n{tag} OK bye\r\n")?;
                return Ok(());
            }
            _ => write!(out, "{tag} OK done\r\n")?,
        }
    }
    Ok(())
}
