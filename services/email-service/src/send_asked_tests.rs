//! The gate every agent's mail passes (#1348 a), against a mail server on the loopback.

use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::loopback::Smtp;
use yantrik_service_sdk::gate::{self, Authority};

/// What the stand-in shell has been told a grant is for, and which ones are spent. The real shell
/// does this (granted, unspent, unexpired, bound to app, action and exact arguments); the
/// stand-in does the same so the service's side is what is tested.
static GRANTS: Mutex<Option<HashMap<String, (serde_json::Value, bool)>>> = Mutex::new(None);

fn stand_in_shell() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        gate::spend_grants_with(|id, app, action, args, _caller| {
            let mut all = GRANTS.lock().unwrap_or_else(|e| e.into_inner());
            let Some((bound, spent)) = all.get_or_insert_with(HashMap::new).get_mut(id) else {
                return Err(format!("no approval request `{id}`."));
            };
            if (app, action) != ("shell", "send_mail") {
                return Err("that Allow is for another action.".into());
            }
            if *spent {
                return Err("that Allow has already been spent.".into());
            }
            if bound != args {
                return Err("that Allow was given for other values than these.".into());
            }
            *spent = true;
            Ok(())
        });
    });
}

/// The person allows `mail` on a card: the shell now holds a grant bound to what was shown.
fn allowed(id: &str, mail: &SendAskedRequest) -> String {
    stand_in_shell();
    GRANTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id.to_string(), (mail.card_args(), false));
    id.to_string()
}

fn authority(mode: &str) -> Authority {
    Authority { ceiling: "dangerous".into(), mode: gate::Mode::named(mode), granted: false, asks_above: None }
}

type Changes = Vec<(&'static str, Box<dyn Fn(&mut SendAskedRequest)>)>;

fn mail() -> SendAskedRequest {
    SendAskedRequest {
        account: "ada@example.com".into(),
        to: vec!["priya@example.com".into()],
        cc: vec!["eve@example.com".into()],
        bcc: vec!["dan@example.com".into()],
        subject: "Hello".into(),
        body: "Thanks!\nSee you <soon> & well.".into(),
        in_reply_to: None,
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
    gate_and_send(request, &account(smtp.port), authority(mode), &|a, c| smtp_send(a, c, true))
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
    assert!(again.message.contains("already been spent"), "{}", again.message);
    assert_eq!(smtp.received().len(), 1);
}

#[test]
fn no_grant_or_an_unknown_one_sends_nothing_and_says_which() {
    let smtp = Smtp::start();
    stand_in_shell();
    for mode in ["plan", "ask", "auto", "bypass"] {
        let err = send(&mail(), &smtp, mode).expect_err(mode);
        assert_eq!(err.code, -32010, "{mode}: {err:?}");
        assert!(err.message.contains("GRANT"), "{mode}: {}", err.message);
    }
    let mut invented = mail();
    invented.approval_id = Some("never-raised".into());
    let err = send(&invented, &smtp, "ask").expect_err("an id nobody raised");
    assert_eq!(err.code, -32011);
    assert!(err.message.contains("no approval request"), "{}", err.message);
    // A blank id is no id.
    invented.approval_id = Some("  ".into());
    assert_eq!(send(&invented, &smtp, "auto").expect_err("blank").code, -32010);
    assert!(smtp.received().is_empty());
}

/// Full bypass asks nobody and says so itself; the service reads the mode, the caller cannot claim it.
#[test]
fn full_bypass_alone_sends_without_an_id() {
    let smtp = Smtp::start();
    send(&mail(), &smtp, "bypass_all").expect("full bypass asks nothing");
    assert_eq!(smtp.received().len(), 1);
}

#[test]
fn a_line_break_in_any_header_value_is_refused_not_cleaned() {
    let smtp = Smtp::start();
    let hostile = "x\r\nBcc: attacker@evil.example";
    let cases: Changes = vec![
        ("subject", Box::new(move |m| m.subject = hostile.into())),
        ("subject lf", Box::new(|m| m.subject = "a\nb".into())),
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
    // The person's own send path refuses it too (same builder).
    let compose = ComposeRequest { to: vec!["a@example.com".into()], cc: vec![], bcc: vec![], subject: hostile.into(), body: "b".into(), reply_to_id: None, signature: None };
    assert_eq!(smtp_send(&account(smtp.port), &compose, false).unwrap_err().code, -32602);
    assert!(smtp.received().is_empty());
}

#[test]
fn a_mail_that_could_not_go_does_not_burn_the_allow() {
    let smtp = Smtp::start();
    let mut m = mail();
    m.to = vec!["not an address".into()];
    let attempt = with_id("t-badaddr", m.clone(), &m);
    assert_eq!(send(&attempt, &smtp, "ask").unwrap_err().code, -32602);
    let all = GRANTS.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!all.as_ref().unwrap()["t-badaddr"].1, "the Allow was spent on a mail that could not go");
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

/// Only a loopback address gets the relaxed transport; a name that merely looks like one never does.
#[test]
fn the_relaxed_transport_is_for_loopback_addresses_alone() {
    for yes in ["localhost", "LOCALHOST", "127.0.0.1", "127.9.9.9", "::1", "[::1]"] {
        assert!(is_loopback(yes), "{yes}");
    }
    for no in [
        "smtp.example.com", "127.0.0.1.evil.example", "localhost.evil.example", "evil-localhost",
        "10.0.0.1", "192.168.1.5", "0.0.0.0", "8.8.8.8", "", "127.0.0.1@evil.example", "::ffff:8.8.8.8",
    ] {
        assert!(!is_loopback(no), "{no}");
    }
    let main = production(include_str!("main.rs"));
    assert_eq!(main.matches("builder_dangerous(").count(), 1, "a second dangerous builder");
    assert_eq!(main.matches("dangerous_accept_invalid_certs(").count(), 1);
    let at = main.find("builder_dangerous(").unwrap();
    let guard = main[..at].rfind("if is_loopback(server) {").expect("the dangerous builder is behind the loopback test");
    assert!(at - guard < 900, "the dangerous builder is no longer inside the loopback branch");
    // Both relaxations sit in that one branch, which returns before the ordinary path.
    assert!(main[guard..].find("return Ok(").unwrap() < main[guard..].find("let builder = if port == 465").unwrap());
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
                let name = path.file_name().unwrap().to_string_lossy();
                if forbidden == "lettre::" || !matches!(&*name, "main.rs" | "setup.rs") {
                    // Inside the service only the builder file, the settings test and the
                    // failure namer (which only reads lettre's error text) mention lettre.
                    if !matches!(&*name, "main.rs" | "setup.rs" | "connect.rs" | "send_asked_tests.rs") {
                        assert!(!code.contains(forbidden), "{} speaks SMTP ({forbidden})", path.display());
                    }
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
    // And inside main.rs, a mail reaches `mailer.send` through `smtp_send` alone, whose callers
    // are the person's own `email.send_message` (desktop programs only) and `gate_and_send`.
    let main = production(include_str!("main.rs"));
    assert_eq!(main.matches("mailer.send(").count(), 1, "a second place sends a mail");
    assert_eq!(main.matches("smtp_send(").count(), 3, "a new caller of smtp_send (definition, send_message, send_asked)");
    assert!(main.contains("smtp_send(a, c, true)"));
    assert!(main.contains("smtp_send(&account, &compose, false)"));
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
    let gate = main.split("fn gate_and_send(").nth(1).unwrap();
    let gate = &gate[..gate.find("\nimpl EmailHandler").unwrap()];
    let (permit, deliver) = (gate.find("gate::permit(").unwrap(), gate.find("deliver(account").unwrap());
    assert!(permit < deliver, "the mail is delivered before the grant is spent");
    // The handler gets its account through get_account: the OAuth refresh runs there, once.
    let handler = main.split("fn send_asked(").nth(1).unwrap();
    assert!(handler[..handler.find("\n    }\n").unwrap()].contains("self.get_account("));
    // A peer that is not a desktop program is still refused `send_message` (see the older test).
}

/// Nothing about a mail reaches a log above debug.
#[test]
fn no_log_line_above_debug_carries_the_mail() {
    for (file, text) in [("main.rs", include_str!("main.rs"))] {
        let code = production(text);
        let lines: Vec<&str> = code.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if line.contains("tracing::info!") || line.contains("tracing::warn!") || line.contains("tracing::error!") {
                let window = lines[i..(i + 6).min(lines.len())].join(" ");
                let call = &window[..window.find(");").unwrap_or(window.len())];
                for secret in ["compose.subject", "compose.body", "compose.to", "compose.cc", "compose.bcc", "request.subject", "request.body", "request.to", "request.bcc", "subject =", "subject:"] {
                    assert!(!call.contains(secret), "{file}:{}: a log line carries mail ({secret}): {call}", i + 1);
                }
            }
        }
    }
}
