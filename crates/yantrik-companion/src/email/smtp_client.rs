//! Sending mail from the companion: ask the person, then hand the mail to the email service.
//!
//! The companion no longer speaks SMTP. The email service's builder is the only one in the tree
//! (#1348): this file raises the person's card, keeps the id of the Allow, and calls
//! `email.send_asked` with the mail and that id. The SERVICE spends the grant, bound to the exact
//! mail it delivers, so a caller can hand over an id and never a "yes". A mode that asks nobody
//! (full bypass) hands over no id and the service reads the mode itself.

use yantrik_companion_tools::outward::{ask_person_before_sending, OutgoingMail, Permit};
use yantrik_ipc_contracts::email::{method, SendAskedRequest};
use yantrik_ipc_transport::sync_client::SyncRpcClient;

use crate::config::EmailAccountConfig;

/// How long the service gets to hand a mail to the mail server.
const SERVICE_WAIT: std::time::Duration = std::time::Duration::from_secs(90);

/// Send an email.
///
/// **Asks the person first**, in every mode but their full bypass (the desktop's own card, the
/// shell's approvals module): a send is outward and cannot be undone. On VM 520 the companion
/// replied to three emails from the person's account with no card in `auto` and in `ask`, because
/// nothing between the tool and this function asked. Every email tool that sends ends here, so the
/// question is asked here, once, before anything is dialled; `tests::` pins that it comes first
/// and that nothing but the email service speaks SMTP.
pub fn send_email(
    account: &EmailAccountConfig,
    to: &str,
    subject: &str,
    body: &str,
    in_reply_to: Option<&str>,
) -> Result<(), String> {
    let recipients = [recipient_address(to)?];
    let permit = ask(&account.email, &recipients, &[], subject, body, in_reply_to, false)?;
    let sent = deliver(account, &recipients, &[], subject, body, in_reply_to, &permit);
    permit.finish(sent.is_ok());
    sent
}

/// One mail to every one of `recipients`, behind ONE card that lists all of them (bound to
/// exactly that set), not one card per person. The recipients are Bcc and the mail is addressed
/// to the account itself, so nobody sees the others and one Allow covers the one mail it was
/// asked for (a grant is spent once). `Err` is the refusal to ask or the person's no: nothing was
/// sent to anyone. Otherwise each recipient's outcome, which is the one mail's outcome.
pub fn send_email_to_each(
    account: &EmailAccountConfig,
    recipients: &[String],
    subject: &str,
    body: &str,
    in_reply_to: Option<&str>,
) -> Result<Vec<(String, Result<(), String>)>, String> {
    let to = [account.email.clone()];
    let bare = recipients.iter().map(|r| recipient_address(r)).collect::<Result<Vec<_>, _>>()?;
    let permit = ask(&account.email, &to, &bare, subject, body, in_reply_to, true)?;
    let outcome = deliver(account, &to, &bare, subject, body, in_reply_to, &permit);
    permit.finish(outcome.is_ok());
    Ok(bare.iter().map(|r| (r.clone(), outcome.clone())).collect())
}

/// The address a recipient is, and nothing else: `Name <addr>` becomes `addr`, so the card and the
/// delivery name the same mailbox. The email service accepts only a bare address (a display name
/// can make the card read as someone other than the address delivered to), and this is done HERE,
/// before the card is built, so what the person sees is exactly what is sent. The service's rule
/// is not loosened: what is still not a bare address after this is refused, with a sentence.
///
/// One angle-address at the end is the only shape stripped. A group, several addresses in one
/// entry, a stray bracket, a quoted local part or a non-ASCII name are not guessed at.
pub fn recipient_address(raw: &str) -> Result<String, String> {
    let entry = raw.trim();
    let address = if entry.contains(['<', '>']) {
        let (name, rest) = entry.rsplit_once('<').ok_or_else(|| not_an_address(entry, "a stray bracket"))?;
        let inner = rest.strip_suffix('>').ok_or_else(|| not_an_address(entry, "an angle address that does not end the entry"))?;
        if name.contains(['<', '>']) || inner.contains(['<', '>']) {
            return Err(not_an_address(entry, "more than one angle address"));
        }
        inner.trim()
    } else {
        entry
    };
    yantrik_ipc_contracts::email::bare_address(address)
        .map(|()| address.to_string())
        .map_err(|why| not_an_address(entry, why))
}

fn not_an_address(entry: &str, why: &str) -> String {
    let shown: String = entry.chars().take(80).collect();
    format!("`{shown}` is not an email address I can send to ({why}). Use one plain address, name@domain. Nothing was sent.")
}

/// The entries of a recipient header (`To:`), split on the commas that separate them: not on one
/// inside a quoted name (`"Doe, Jane" <j@x.example>`) or an angle address.
pub fn split_recipients(header: &str) -> Vec<String> {
    let (mut entries, mut current) = (Vec::new(), String::new());
    let (mut quoted, mut escaped, mut angle) = (false, false, false);
    for c in header.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' if !quoted && !angle => {
                entries.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    entries.push(current);
    entries.into_iter().map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).collect()
}

/// The person's say, on the desktop's own card, before anything is dialled.
fn ask(
    from: &str,
    to: &[String],
    bcc: &[String],
    subject: &str,
    body: &str,
    in_reply_to: Option<&str>,
    one_mail_for_all: bool,
) -> Result<Permit, String> {
    ask_person_before_sending(&OutgoingMail { account: from, to, cc: &[], bcc, subject, body, in_reply_to, one_mail_for_all })
}

/// Hand the mail and the id of the Allow to the email service. Private: the only ways in are the
/// two functions above, which ask first.
fn deliver(
    account: &EmailAccountConfig,
    to: &[String],
    bcc: &[String],
    subject: &str,
    body: &str,
    in_reply_to: Option<&str>,
    permit: &Permit,
) -> Result<(), String> {
    let request = SendAskedRequest {
        account: account.email.clone(),
        to: to.to_vec(),
        cc: Vec::new(),
        bcc: bcc.to_vec(),
        subject: subject.to_string(),
        body: body.to_string(),
        in_reply_to: in_reply_to.map(str::to_string),
        approval_id: permit.grant().map(str::to_string),
    };
    let params = serde_json::to_value(&request).map_err(|e| format!("Build email failed: {e}"))?;
    SyncRpcClient::for_service("email")
        .with_timeout(SERVICE_WAIT)
        .call(method::SEND_ASKED, params)
        .map(|_| ())
        .map_err(|e| format!("Send failed: {}", e.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> EmailAccountConfig {
        serde_json::from_value(serde_json::json!({
            "name": "Ada", "email": "ada@example.com", "provider": "imap", "password": "not-a-real-password"
        }))
        .unwrap()
    }

    /// With no desktop to ask, nothing is sent: an unreachable shell is a no.
    #[test]
    fn a_send_with_nobody_to_ask_sends_nothing() {
        let err = send_email(&account(), "priya@example.com", "Hi", "Hello", None).unwrap_err();
        assert!(err.to_lowercase().contains("nothing was sent"), "{err}");
        assert!(!err.contains("Send failed"), "the question was not asked first: {err}");
    }

    #[test]
    fn a_name_and_angle_address_is_stripped_to_the_address_before_the_card() {
        for (raw, want) in [
            ("priya@example.com", "priya@example.com"),
            ("  priya@example.com  ", "priya@example.com"),
            ("Priya Rao <priya@example.com>", "priya@example.com"),
            ("\"Rao, Priya\" <priya@example.com>", "priya@example.com"),
            ("\"priya@evil.example\" <real@example.com>", "real@example.com"),
            ("<priya@example.com>", "priya@example.com"),
        ] {
            assert_eq!(recipient_address(raw).as_deref(), Ok(want), "{raw}");
        }
        // Not guessed at: refused with a sentence, nothing sent.
        for raw in [
            "a@example.com, b@example.com", "Group: a@example.com, b@example.com;", "Name <a@example.com> <b@example.com>",
            "Name <a@example.com", "Name a@example.com>", "\"a b\"@example.com", "Priya <p@münchen.example>", "", "   ", "no-at-sign",
            "Name <a@example.com> trailing", "Name <\"x\"@example.com>",
        ] {
            let err = recipient_address(raw).expect_err(raw);
            assert!(err.contains("Nothing was sent") && err.contains("not an email address"), "{raw}: {err}");
        }
    }

    /// What the card shows and what the service delivers to are the same bytes: the stripped
    /// address passes the service's own rule.
    #[test]
    fn the_stripped_address_is_one_the_service_accepts() {
        for raw in ["Priya <priya@example.com>", "\"Rao, Priya\" <priya@example.com>", "priya@example.com"] {
            let address = recipient_address(raw).unwrap();
            assert!(yantrik_ipc_contracts::email::bare_address(&address).is_ok());
        }
    }

    #[test]
    fn a_header_is_split_on_the_commas_between_entries_only() {
        assert_eq!(
            split_recipients("a@example.com, \"Doe, Jane\" <j@example.com>,  Bob <b@example.com> ,"),
            ["a@example.com", "\"Doe, Jane\" <j@example.com>", "Bob <b@example.com>"]
        );
        assert_eq!(split_recipients("Doe, Jane <j@example.com>").len(), 2, "an unquoted comma does separate entries: the first is then refused, not guessed");
        assert!(split_recipients("").is_empty());
        let all: Vec<String> = split_recipients("A <a@example.com>, \"B, C\" <c@example.com>").iter().map(|e| recipient_address(e).unwrap()).collect();
        assert_eq!(all, ["a@example.com", "c@example.com"]);
    }

    /// The question is the first thing each public sender does and the companion itself speaks no
    /// SMTP: the email service's builder is the only one in the tree (the workspace-wide test is
    /// the email service's `no_other_file_speaks_smtp`).
    #[test]
    fn the_question_comes_first_and_the_companion_speaks_no_smtp() {
        let source = include_str!("smtp_client.rs");
        let production = source.split("#[cfg(test)]").next().unwrap();
        for name in ["pub fn send_email(", "pub fn send_email_to_each("] {
            let body = production.split(name).nth(1).unwrap_or_else(|| panic!("{name}"));
            let body = &body[..body.find("\n}\n").unwrap()];
            let asked = body.find("ask(").unwrap_or_else(|| panic!("{name} does not ask"));
            let delivered = body.find("deliver(").unwrap_or_else(|| panic!("{name} does not deliver"));
            assert!(asked < delivered, "{name} delivers before it asks");
            assert!(body.contains("permit.finish("), "{name} does not write down a send that ran unasked");
        }
        assert!(production.contains("\nfn deliver("), "deliver is not private");
        assert_eq!(production.matches("deliver(").count(), 3, "a new caller of deliver: it must ask first");
        // It never spends a grant itself, and never speaks SMTP.
        for forbidden in ["consume_approval", "lettre", "SmtpTransport", "\"yes\""] {
            assert!(!production.replace(&format!("\"{forbidden}\""), "").contains(&format!("{forbidden}(")), "{forbidden}");
        }
        assert!(!production.contains("lettre::") && !production.contains("SmtpTransport"));
        let manifest = include_str!("../../Cargo.toml");
        assert!(!manifest.lines().any(|l| l.trim_start().starts_with("lettre")), "the companion depends on lettre again");
    }
}
