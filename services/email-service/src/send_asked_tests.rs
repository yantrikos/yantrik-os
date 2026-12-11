//! The gate every agent's mail passes (#1348 a), against a mail server on the loopback.

use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::loopback::{Smtp, Starttls};
use crate::send_asked::gate_and_send;
use crate::smtp::{is_loopback, smtp_send};
use yantrik_ipc_transport::gate::{self, Authority, CallingAgent};
use yantrik_ipc_transport::unasked::Record;

/// One grant as the stand-in shell holds it: what it is bound to, who asked, whether it is spent.
struct Grant {
    bound: serde_json::Value,
    agent: Option<String>,
    spent: bool,
}

static GRANTS: Mutex<Option<HashMap<String, Grant>>> = Mutex::new(None);

/// A stand-in for the shell's `consume_approval`, with the real shell's sentences (including the
/// one that quotes the approved arguments, which the service must not relay): granted, unspent,
/// bound to the exact arguments, and for the agent that asked.
fn stand_in_shell() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        gate::spend_grants_with(|id, app, action, args, caller| {
            let mut all = GRANTS.lock().unwrap_or_else(|e| e.into_inner());
            let Some(grant) = all.get_or_insert_with(HashMap::new).get_mut(id) else {
                return Err(format!("no approval request `{id}` — it may have been dropped when the shell restarted. Ask again."));
            };
            if grant.spent {
                return Err(format!("`{id}` was already used. A grant authorises one action once."));
            }
            if (app, action) != ("shell", "send_mail") {
                return Err(format!("`{id}` was approved for action `shell.send_mail`, not `{app}.{action}`."));
            }
            if grant.bound != *args {
                return Err(format!("`{id}` was approved for `shell.send_mail` with arguments {}, and this call carries {args}.", grant.bound));
            }
            // The shell's own rule, shared: a call that names no agent does not spend an agent's grant.
            gate::grant_belongs(id, grant.agent.as_deref().unwrap_or_default(), caller.map(|c| Ok(c.token.as_str())), app, action)?;
            grant.spent = true;
            Ok(())
        });
    });
}

/// The person allows `mail` on a card asked for by `agent`: the shell now holds a grant bound to what was shown.
fn allowed_for(id: &str, mail: &SendAskedRequest, agent: Option<&str>) -> String {
    stand_in_shell();
    GRANTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(
        id.to_string(),
        Grant { bound: mail.card_args(), agent: agent.map(str::to_string), spent: false },
    );
    id.to_string()
}

fn allowed(id: &str, mail: &SendAskedRequest) -> String {
    allowed_for(id, mail, None)
}

fn authority(mode: &str) -> Authority {
    Authority { ceiling: "dangerous".into(), mode: gate::Mode::named(mode), granted: false, asks_above: None }
}

type Changes = Vec<(&'static str, Box<dyn Fn(&mut SendAskedRequest)>)>;

/// What the shell was asked to write down, in order, and whether it agrees to.
struct Recorder {
    lines: Mutex<Vec<(String, serde_json::Value)>>,
    agree: bool,
}

impl Recorder {
    fn new(agree: bool) -> Recorder {
        Recorder { lines: Mutex::new(Vec::new()), agree }
    }

    fn record(&self, r: &Record<'_>) -> Result<(), String> {
        if !self.agree {
            return Err("the shell is not in a bypass".into());
        }
        self.lines.lock().unwrap().push((format!("{}.{} in {}", r.app, r.action, r.mode), r.args.clone()));
        Ok(())
    }
}

fn mail() -> SendAskedRequest {
    SendAskedRequest {
        account: "ada@example.com".into(),
        to: vec!["priya@example.com".into()],
        cc: vec!["eve@example.com".into()],
        bcc: vec!["dan@example.com".into()],
        subject: "Hello".into(),
        body: "Thanks!\nSee you <soon> & well.".into(),
        in_reply_to: Some("<t1@example.com>".into()),
        approval_id: None,
    }
}

fn account(port: u16) -> Account {
    Account {
        id: "ada".into(),
        email: "ada@example.com".into(),
        imap_server: "127.0.0.1".into(),
        smtp_server: "127.0.0.1".into(),
        smtp_port: port,
        ..Account::default()
    }
}

/// The real builder and a real SMTP conversation with the loopback server.
fn send(request: &SendAskedRequest, smtp: &Smtp, mode: &str) -> Result<(), ServiceError> {
    send_as(request, smtp, mode, None, &Recorder::new(true))
}

fn send_as(request: &SendAskedRequest, smtp: &Smtp, mode: &str, agent: Option<&str>, recorder: &Recorder) -> Result<(), ServiceError> {
    let caller = agent.map(|t| CallingAgent { token: t.to_string(), pid: Some(1) });
    gate_and_send(request, &account(smtp.port), authority(mode), caller.as_ref(), &|r| recorder.record(r), &|a, c| smtp_send(a, c, true))
}

fn with_id(id: &str, mut m: SendAskedRequest, approval: &SendAskedRequest) -> SendAskedRequest {
    m.approval_id = Some(allowed(id, approval));
    m
}

#[test]
fn an_allowed_mail_is_delivered_once_with_every_recipient_and_both_parts() {
    let smtp = Smtp::start();
    let m = mail();
    send(&with_id("t-ok", m.clone(), &m), &smtp, "ask").expect("an Allow for exactly this mail sends it");
    let got = smtp.received();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].from, "ada@example.com");
    // Bcc is in the envelope (it was dropped in silence before) and in no header.
    let mut rcpts = got[0].rcpts.clone();
    rcpts.sort();
    assert_eq!(rcpts, ["dan@example.com", "eve@example.com", "priya@example.com"]);
    let parsed = mailparse::parse_mail(got[0].data.as_bytes()).unwrap();
    let headers = parsed.headers.iter().map(|h| h.get_key().to_ascii_lowercase()).collect::<Vec<_>>();
    assert!(!headers.contains(&"bcc".to_string()), "{headers:?}");
    assert!(!got[0].data.contains("dan@example.com"), "the Bcc address is not in the message text");
    // multipart/alternative, plain text first, the HTML one escaped.
    assert_eq!(parsed.ctype.mimetype, "multipart/alternative");
    assert_eq!(parsed.subparts.len(), 2);
    assert_eq!(parsed.subparts[0].ctype.mimetype, "text/plain");
    assert_eq!(parsed.subparts[1].ctype.mimetype, "text/html");
    assert_eq!(parsed.subparts[0].get_body().unwrap().replace("\r\n", "\n").trim_end(), m.body);
    let html = parsed.subparts[1].get_body().unwrap();
    assert!(html.contains("See you &lt;soon&gt; &amp; well.") && !html.contains("<soon>"), "{html}");
}

/// Every field of the mail is part of what the Allow is bound to: change one after the card and
/// nothing is delivered, and the person's Allow is not used up on the wrong mail.
#[test]
fn a_mail_that_differs_in_any_field_from_the_one_allowed_sends_nothing() {
    let smtp = Smtp::start();
    let shown = mail();
    let changes: Changes = vec![
        ("to", Box::new(|m| m.to.push("attacker@evil.example".into()))),
        ("to swapped", Box::new(|m| m.to = vec!["attacker@evil.example".into()])),
        ("cc", Box::new(|m| m.cc.clear())),
        ("bcc", Box::new(|m| m.bcc.push("attacker@evil.example".into()))),
        ("subject", Box::new(|m| m.subject.push('!'))),
        ("body", Box::new(|m| m.body.push(' '))),
        ("account", Box::new(|m| m.account = "mallory@example.com".into())),
        ("thread changed", Box::new(|m| m.in_reply_to = Some("<other-thread@example.com>".into()))),
        ("thread added to a mail with none", Box::new(|m| m.in_reply_to = None)),
    ];
    for (name, change) in changes {
        let mut sent = mail();
        change(&mut sent);
        let id = format!("t-field-{name}");
        let attempt = with_id(&id, sent, &shown);
        let err = send(&attempt, &smtp, "ask").expect_err(name);
        assert!(err.code == -32011 || err.code == -32602, "{name}: {err:?}");
        assert!(smtp.received().is_empty(), "{name}: something was delivered");
    }
    // The grant was never burned by those refusals that reached the shell? It was refused
    // there ("for other values"), so it is still the person's: the right mail still goes.
    let right = with_id("t-field-right", mail(), &shown);
    send(&right, &smtp, "ask").expect("the mail that was shown still goes");
    assert_eq!(smtp.received().len(), 1);
}

#[test]
fn a_grant_is_spent_once_two_calls_with_one_id_send_one_mail() {
    let smtp = Smtp::start();
    let m = mail();
    let first = with_id("t-once", m.clone(), &m);
    send(&first, &smtp, "ask").unwrap();
    let again = send(&first, &smtp, "ask").expect_err("the second call with the same id");
    assert_eq!(again.code, -32011, "{again:?}");
    assert!(again.message.contains("already used"), "{}", again.message);
    assert_eq!(smtp.received().len(), 1);
}

#[test]
fn no_grant_or_an_unknown_one_sends_nothing_and_says_which() {
    let smtp = Smtp::start();
    stand_in_shell();
    for mode in ["plan", "ask", "auto", "bypass"] {
        let err = send(&mail(), &smtp, mode).expect_err(mode);
        assert_eq!(err.code, -32010, "{mode}: {err:?}");
        // This method's own door: ask for shell.send_mail, hand the id over as `approval_id`; never `grant`.
        assert!(err.message.contains("approval_id") && err.message.contains("shell") && err.message.contains("send_mail"), "{mode}: {}", err.message);
        assert!(err.message.contains("Do not send the id as `grant`"), "{mode}: {}", err.message);
    }
    let mut invented = mail();
    invented.approval_id = Some("never-raised".into());
    let err = send(&invented, &smtp, "ask").expect_err("an id nobody raised");
    assert_eq!(err.code, -32011);
    assert!(err.message.contains("unknown or has expired"), "{}", err.message);
    // An id with odd characters is unknown too, and never reaches the shell.
    invented.approval_id = Some("a — `b`".into());
    assert!(send(&invented, &smtp, "ask").expect_err("odd id").message.contains("unknown or has expired"));
    // A blank id is no id.
    invented.approval_id = Some("  ".into());
    assert_eq!(send(&invented, &smtp, "auto").expect_err("blank").code, -32010);
    assert!(smtp.received().is_empty());
}

/// Full bypass asks nobody: the service reads the mode, and the call is written into the record of
/// unasked actions BEFORE the mail goes (the same road every other app's unasked call takes).
#[test]
fn full_bypass_alone_sends_without_an_id_and_only_after_it_is_recorded() {
    let smtp = Smtp::start();
    let recorder = Recorder::new(true);
    send_as(&mail(), &smtp, "bypass_all", None, &recorder).expect("full bypass asks nothing");
    assert_eq!(smtp.received().len(), 1);
    let lines = recorder.lines.lock().unwrap();
    assert_eq!(lines.len(), 1, "one line in the record");
    assert_eq!(lines[0].0, "shell.send_mail in bypass_all");
    assert_eq!(lines[0].1, mail().card_args(), "the record names exactly what went");
}

/// The mode file says full bypass but the shell, asked to write the line, refuses (it is not itself
/// in a bypass: the file was forged, or the shell is gone): nothing is sent.
#[test]
fn a_full_bypass_send_the_shell_will_not_record_sends_nothing() {
    let smtp = Smtp::start();
    let err = send_as(&mail(), &smtp, "bypass_all", None, &Recorder::new(false)).expect_err("the recorder refused");
    assert_eq!(err.code, -32012, "{err:?}");
    assert!(err.message.contains("nothing was sent") && !err.message.contains("shell is not in a bypass"), "{}", err.message);
    assert!(smtp.received().is_empty());
}

/// An Allow is not recorded as an unasked run: it was asked.
#[test]
fn an_allowed_send_writes_no_unasked_line() {
    let smtp = Smtp::start();
    let recorder = Recorder::new(true);
    let m = mail();
    send_as(&with_id("t-asked", m.clone(), &m), &smtp, "ask", None, &recorder).unwrap();
    assert!(recorder.lines.lock().unwrap().is_empty());
}

/// An id issued to one agent is refused for another, and for no agent at all.
#[test]
fn an_id_issued_to_one_agent_is_refused_for_another() {
    let smtp = Smtp::start();
    let m = mail();
    let mut for_a = m.clone();
    for_a.approval_id = Some(allowed_for("t-agent", &m, Some("agent-a")));
    for who in [Some("agent-b"), None] {
        let err = send_as(&for_a, &smtp, "ask", who, &Recorder::new(true)).expect_err("another agent");
        assert_eq!(err.code, -32011, "{err:?}");
        assert!(smtp.received().is_empty());
    }
    send_as(&for_a, &smtp, "ask", Some("agent-a"), &Recorder::new(true)).expect("the agent it was issued to");
    assert_eq!(smtp.received().len(), 1);
}

/// The shell's sentence for a different mail quotes the approved one; the caller gets a fixed
/// sentence and nothing of the approved mail.
#[test]
fn a_refusal_carries_nothing_of_the_approved_mail() {
    let smtp = Smtp::start();
    let mut approved = mail();
    approved.body = "SECRET-BODY-7 for priya".into();
    approved.subject = "SECRET-SUBJECT-7".into();
    approved.to = vec!["secret-recipient-7@example.com".into()];
    let mut mine = mail();
    mine.approval_id = Some(allowed("t-secret", &approved));
    let err = send(&mine, &smtp, "ask").expect_err("bound to a different mail");
    assert_eq!(err.code, -32011);
    assert!(err.message.contains("different mail"), "{}", err.message);
    for secret in ["SECRET-BODY-7", "SECRET-SUBJECT-7", "secret-recipient-7", "priya"] {
        assert!(!err.message.contains(secret), "the refusal told the caller about the approved mail: {}", err.message);
    }
    // The three states, each in the service's own words.
    let once = with_id("t-secret-ok", mail(), &mail());
    send(&once, &smtp, "ask").expect("the first use");
    let again = send(&once, &smtp, "ask").expect_err("used");
    assert!(again.message.contains("already used") && !again.message.contains('`'), "{}", again.message);
    let mut unknown = mail();
    unknown.approval_id = Some("t-unknown".into());
    assert!(send(&unknown, &smtp, "ask").unwrap_err().message.contains("unknown or has expired"));
}

#[test]
fn a_line_break_in_any_header_value_is_refused_not_cleaned() {
    let smtp = Smtp::start();
    let hostile = "x\r\nBcc: attacker@evil.example";
    let cases: Changes = vec![
        ("subject", Box::new(move |m| m.subject = hostile.into())),
        ("subject lf", Box::new(|m| m.subject = "a\nb".into())),
        ("subject nul", Box::new(|m| m.subject = "a\0b".into())),
        ("subject escape", Box::new(|m| m.subject = "a\u{1b}[31mb".into())),
        ("to control", Box::new(|m| m.to = vec!["a@example.com\u{1}".into()])),
        ("to", Box::new(move |m| m.to = vec![format!("a@example.com{hostile}")])),
        ("cc", Box::new(move |m| m.cc = vec![format!("a@example.com{hostile}")])),
        ("bcc", Box::new(move |m| m.bcc = vec![format!("a@example.com{hostile}")])),
        ("account", Box::new(move |m| m.account = format!("ada@example.com{hostile}"))),
        ("in_reply_to", Box::new(move |m| m.in_reply_to = Some(format!("<a@b>{hostile}")))),
    ];
    for (name, change) in cases {
        let mut m = mail();
        change(&mut m);
        let id = format!("t-crlf-{name}");
        let attempt = with_id(&id, m.clone(), &m);
        let err = send(&attempt, &smtp, "bypass_all").expect_err(name);
        assert_eq!(err.code, -32602, "{name}: {err:?}");
        assert!(smtp.received().is_empty(), "{name}");
    }
    // A tab is not a line break and is fine in a subject.
    let mut tabbed = mail();
    tabbed.subject = "a\tb".into();
    send(&with_id("t-tab", tabbed.clone(), &tabbed), &smtp, "ask").expect("a tab is allowed");
    let before = smtp.received().len();
    // The person's own send path refuses it too (same builder).
    let compose = ComposeRequest { to: vec!["a@example.com".into()], cc: vec![], bcc: vec![], subject: hostile.into(), body: "b".into(), reply_to_id: None, signature: None };
    assert_eq!(smtp_send(&account(smtp.port), &compose, false).unwrap_err().code, -32602);
    assert_eq!(smtp.received().len(), before, "the hostile mail was not sent");
}

/// A recipient is a bare address: every shape in the shared file (a display name, a quoted part,
/// a group, a list in one entry, a non-ASCII name) is refused, in to, cc and bcc, and nothing is
/// sent. The bridge reads the same file.
#[test]
fn a_recipient_that_is_not_a_bare_address_is_refused() {
    let smtp = Smtp::start();
    let vectors: serde_json::Value = serde_json::from_str(include_str!("../../../deploy/yantrik-os/mail-card-vectors.json")).unwrap();
    let refused: Vec<String> = vectors["refused_addresses"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert!(refused.len() >= 20);
    for bad in refused {
        for place in ["to", "cc", "bcc"] {
            let mut m = mail();
            match place {
                "to" => m.to = vec![bad.clone()],
                "cc" => m.cc = vec![bad.clone()],
                _ => m.bcc = vec![bad.clone()],
            }
            let err = send(&with_id("t-addr", m.clone(), &m), &smtp, "bypass_all").expect_err(&bad);
            assert_eq!(err.code, -32602, "{place} {bad:?}: {err:?}");
        }
    }
    assert!(smtp.received().is_empty());
    // The person's own Send is unchanged: the app takes what the composer gave it, a name included.
    let compose = ComposeRequest { to: vec!["Priya <p@example.com>".into()], cc: vec![], bcc: vec![], subject: "s".into(), body: "b".into(), reply_to_id: None, signature: None };
    smtp_send(&account(smtp.port), &compose, false).expect("the app's own road keeps accepting a name");
}

#[test]
fn a_mail_that_could_not_go_does_not_burn_the_allow() {
    let smtp = Smtp::start();
    let mut m = mail();
    m.to = vec!["not an address".into()];
    let attempt = with_id("t-badaddr", m.clone(), &m);
    assert_eq!(send(&attempt, &smtp, "ask").unwrap_err().code, -32602);
    let all = GRANTS.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!all.as_ref().unwrap()["t-badaddr"].spent, "the Allow was spent on a mail that could not go");
    let mut none = mail();
    none.to.clear();
    assert_eq!(send(&none, &smtp, "bypass_all").unwrap_err().code, -32602);
}

/// The person's own Send is unchanged: one plain part, no card, desktop programs only.
#[test]
fn the_persons_own_send_stays_plain_and_uncarded() {
    let smtp = Smtp::start();
    let compose = ComposeRequest { to: vec!["p@example.com".into()], cc: vec![], bcc: vec!["q@example.com".into()], subject: "s".into(), body: "hello".into(), reply_to_id: None, signature: None };
    smtp_send(&account(smtp.port), &compose, false).unwrap();
    let got = smtp.received();
    assert_eq!(got.len(), 1);
    assert!(got[0].rcpts.contains(&"q@example.com".to_string()), "Bcc is sent on the app's road too");
    let parsed = mailparse::parse_mail(got[0].data.as_bytes()).unwrap();
    assert_eq!(parsed.ctype.mimetype, "text/plain");
    assert!(parsed.subparts.is_empty());
}

/// The address decides only what may be relaxed, never whether to log in: a loopback account that
/// has a secret logs in (local mail bridges require it).
#[test]
fn a_loopback_account_with_a_secret_logs_in() {
    let smtp = Smtp::start();
    let mut acct = account(smtp.port);
    acct.password = "bridge-password".into();
    let compose = ComposeRequest { to: vec!["p@example.com".into()], cc: vec![], bcc: vec![], subject: "s".into(), body: "hello".into(), reply_to_id: None, signature: None };
    smtp_send(&acct, &compose, false).unwrap();
    assert_eq!(smtp.received().len(), 1);
    assert_eq!(smtp.logins(), ["ada@example.com"], "the account's login was made, as the account");
    // An account with no secret has no login to make.
    let bare = Smtp::start();
    smtp_send(&account(bare.port), &compose, false).unwrap();
    assert!(bare.logins().is_empty());
}

/// A server that offers STARTTLS and then fails the handshake: the client does not fall back to
/// plain text, so no login and no mail go over the clear.
#[test]
fn a_failed_tls_handshake_never_falls_back_to_plain_text() {
    let smtp = Smtp::start_with(Starttls::Broken);
    let mut acct = account(smtp.port);
    acct.password = "bridge-password".into();
    let compose = ComposeRequest { to: vec!["p@example.com".into()], cc: vec![], bcc: vec![], subject: "s".into(), body: "hello".into(), reply_to_id: None, signature: None };
    assert!(smtp_send(&acct, &compose, false).is_err(), "the handshake failed, so the send must fail");
    assert!(smtp.logins().is_empty(), "a login went over a connection whose TLS failed");
    assert!(smtp.received().is_empty());
}

/// Only a loopback address gets the relaxed transport; a name that merely looks like one never does.
#[test]
fn the_relaxed_transport_is_for_loopback_addresses_alone() {
    for yes in ["localhost", "LOCALHOST", "127.0.0.1", "127.9.9.9", "::1", "[::1]"] {
        assert!(is_loopback(yes), "{yes}");
    }
    for no in [
        "smtp.example.com", "127.0.0.1.evil.example", "localhost.evil.example", "evil-localhost",
        "10.0.0.1", "192.168.1.5", "0.0.0.0", "8.8.8.8", "", "127.0.0.1@evil.example", "::ffff:8.8.8.8", "localhost.", "::", "::ffff:127.0.0.1",
    ] {
        assert!(!is_loopback(no), "{no}");
    }
    let smtp = production(include_str!("smtp.rs"));
    for file in [production(include_str!("main.rs")), production(include_str!("send_asked.rs")), production(include_str!("setup.rs"))] {
        assert!(!file.contains("builder_dangerous(") && !file.contains("dangerous_accept_invalid_certs("));
    }
    assert_eq!(smtp.matches("builder_dangerous(").count(), 1, "a second dangerous builder");
    assert_eq!(smtp.matches("dangerous_accept_invalid_certs(").count(), 1);
    let at = smtp.find("builder_dangerous(").unwrap();
    let guard = smtp[..at].rfind("if is_loopback(server) {").expect("the dangerous builder is behind the loopback test");
    assert!(at - guard < 900, "the dangerous builder is no longer inside the loopback branch");
    // Both relaxations sit in that one branch, which returns before the ordinary path; and the
    // branch uses STARTTLS when offered (never a plain fallback after a failed handshake).
    assert!(smtp[guard..].find("return Ok(").unwrap() < smtp[guard..].find("let builder = if port == 465").unwrap());
    assert!(smtp[guard..].contains("Tls::Opportunistic("));
}

/// The loopback server speaks IMAP's handshake too (later steps teach it mail).
#[test]
fn the_loopback_imap_greets_and_logs_out() {
    use std::io::{BufRead, BufReader, Write};
    let imap = crate::loopback::Imap::start();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", imap.port)).unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
    assert!(lines.next().unwrap().unwrap().starts_with("* OK"));
    stream.write_all(b"a1 LOGOUT\r\n").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "* BYE");
}

// ── The shape of the code: no road around the gate ──────────────────────────────────────────

fn production(text: &str) -> &str {
    text.split("#[cfg(test)]\nmod tests {").next().unwrap_or(text)
}

fn rust_files(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if name == "target" || name == ".git" || name == "node_modules" {
            continue;
        }
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// Nothing in the tree but this service's builder speaks SMTP: no `lettre` and no `SmtpTransport`
/// in any Rust file or manifest of the repository outside `services/email-service`, and inside it
/// only `main.rs` builds and sends a mail (`setup.rs` signs in to test settings and sends none).
#[test]
fn no_other_file_speaks_smtp() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let own = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).canonicalize().unwrap();
    let mut files = Vec::new();
    for dir in ["crates", "services", "apps", "deploy", "xtask", "examples", "templates"] {
        rust_files(&root.join(dir), &mut files);
    }
    assert!(files.len() > 100, "the scan found {} files: is the path right?", files.len());
    for path in files {
        let inside = path.canonicalize().unwrap().starts_with(&own);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let code = production(&text);
        for forbidden in ["lettre::", "SmtpTransport", "AsyncSmtpTransport"] {
            if inside {
                // Inside the service: the builder file, the settings test (signs in, sends nothing),
                // the gate (parses addresses) and the failure namer (reads lettre's error text).
                let name = path.file_name().unwrap().to_string_lossy();
                let allowed = ["smtp.rs", "setup.rs", "connect.rs", "send_asked.rs", "send_asked_tests.rs", "main.rs"];
                if !allowed.contains(&&*name) || (forbidden != "lettre::" && !["smtp.rs", "setup.rs", "connect.rs", "send_asked_tests.rs"].contains(&&*name)) {
                    assert!(!code.contains(forbidden), "{} speaks SMTP ({forbidden})", path.display());
                }
            } else if !text.contains("no_other_file_speaks_smtp") {
                assert!(!code.contains(forbidden), "{} speaks SMTP ({forbidden}) outside the email service", path.display());
            }
        }
    }
    // Manifests: only the service lists lettre as a dependency (the shell crate lists it too, for
    // a reason that is not a send: it names no use in source, checked by the scan above).
    for entry in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        let manifest = std::fs::read_to_string(entry.path().join("Cargo.toml")).unwrap_or_default();
        if entry.file_name() == "yantrik-ui" {
            continue;
        }
        assert!(!manifest.lines().any(|l| l.trim_start().starts_with("lettre")), "{} depends on lettre", entry.path().display());
    }
    // And inside the service a mail reaches `mailer.send` through `smtp_send` alone (smtp.rs),
    // whose callers are the person's own `email.send_message` (desktop programs only) and the gate.
    let (smtp, main, gate) = (production(include_str!("smtp.rs")), production(include_str!("main.rs")), production(include_str!("send_asked.rs")));
    assert_eq!(smtp.matches("mailer.send(").count(), 1, "a second place sends a mail");
    assert!(!main.contains("mailer.send(") && !gate.contains("mailer.send("));
    assert_eq!(smtp.matches("fn smtp_send(").count(), 1);
    assert_eq!(main.matches("smtp_send(").count(), 1, "a new caller of smtp_send in main.rs: it must be the person's own send_message");
    assert!(main.contains("smtp::smtp_send(&account, &compose, false)"));
    assert_eq!(gate.matches("smtp_send(").count(), 1, "the gate's one caller");
    assert!(gate.contains("smtp_send(a, c, true)"));
}

/// `email.send_message` answers the desktop's own programs only and `email.send_asked` is not on
/// that list because a grant, not a peer, is its gate; and the gate is reached before delivery.
#[test]
fn the_only_ungated_road_is_the_desktops_own_and_the_gate_spends_before_it_delivers() {
    let main = production(include_str!("main.rs"));
    let peers = main.split("desktop_programs_only(peer, method)").next().unwrap();
    let listed = &peers[peers.rfind("matches!(").unwrap()..];
    assert!(listed.contains("method::SEND_MESSAGE"), "send_message left the desktop-only list");
    assert!(!listed.contains("SEND_ASKED"), "send_asked is gated by a grant, not by who is calling");
    let gate = production(include_str!("send_asked.rs"));
    let body = gate.split("pub(crate) fn gate_and_send(").nth(1).unwrap();
    let body = &body[..body.find("\nimpl EmailHandler").unwrap()];
    let (spend, record, deliver) = (body.find("authority.spend(").unwrap(), body.find("unasked::decide_with(").unwrap(), body.find("deliver(account").unwrap());
    assert!(spend < deliver && record < deliver, "the mail is delivered before the grant is spent or the send is recorded");
    // The agent the call arrived as is handed to the spend, and the shell's own sentence is never relayed.
    assert!(body.contains("caller)"), "the calling agent is not passed to the spend");
    assert!(!body.contains("refuse(GRANT_REFUSED, &why)"), "the shell's refusal is relayed");
    // The handler gets its account through get_account: the OAuth refresh runs there, once.
    let handler = gate.split("fn send_asked(").nth(1).unwrap();
    assert!(handler.contains("self.get_account("));
    // The peer's pid reaches it (handle_from), beside the agent token.
    assert!(main.contains("self.send_asked(params, peer.map(|p| p.pid as u32))"));
}

/// Nothing about a mail reaches a log above debug.
#[test]
fn no_log_line_above_debug_carries_the_mail() {
    for (file, text) in [("main.rs", include_str!("main.rs")), ("smtp.rs", include_str!("smtp.rs")), ("send_asked.rs", include_str!("send_asked.rs"))] {
        let code = production(text);
        let lines: Vec<&str> = code.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if line.contains("tracing::info!") || line.contains("tracing::warn!") || line.contains("tracing::error!") {
                let window = lines[i..(i + 6).min(lines.len())].join(" ");
                let call = &window[..window.find(");").unwrap_or(window.len())];
                for secret in ["compose.subject", "compose.body", "compose.to", "compose.cc", "compose.bcc", "request.subject", "request.body", "request.to", "request.bcc", "request.in_reply_to", "subject =", "subject:", "why", "args"] {
                    assert!(!call.contains(secret), "{file}:{}: a log line carries mail ({secret}): {call}", i + 1);
                }
            }
        }
    }
}

/// The shell may name the process an agent's call came from; nobody else may (#1666).
#[test]
fn the_agents_pid_is_believed_only_from_the_shell() {
    use crate::send_asked::vouched_pid;
    let exe = |pid: u32| Some(if pid == 10 { "/opt/yantrik/bin/yantrik-ui".to_string() } else { "/usr/bin/python3".to_string() });
    assert_eq!(vouched_pid(Some(10), Some(77), exe), Some(77), "the shell vouches for the agent's process");
    assert_eq!(vouched_pid(Some(11), Some(77), exe), Some(11), "anyone else's claim is dropped");
    assert_eq!(vouched_pid(Some(10), None, exe), Some(10));
    assert_eq!(vouched_pid(Some(10), Some(0), exe), Some(10));
    assert_eq!(vouched_pid(None, Some(77), exe), None);
}

/// Round 3 (#1672): a mail server that does not take the mail after the Allow is spent comes back with
/// a code of its own, so the shell can tell it from a service that could not be reached (-32000).
#[test]
fn a_provider_failure_after_the_allow_has_a_code_of_its_own() {
    stand_in_shell();
    let m = mail();
    let id = allowed("t-provider", &m);
    let request = SendAskedRequest { approval_id: Some(id), ..m };
    let err = gate_and_send(
        &request,
        &account(1),
        authority("ask"),
        None,
        &|_| Ok(()),
        &|_, _| Err(ServiceError { code: -32000, message: "SMTP: 550 mailbox unavailable".into() }),
    )
    .expect_err("the provider said no");
    assert_eq!(err.code, -32013, "{err:?}");
    assert!(err.message.contains("550"), "{err:?}");
}
