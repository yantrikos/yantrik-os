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
    let recipients = [to.to_string()];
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
    let permit = ask(&account.email, &to, recipients, subject, body, in_reply_to, true)?;
    let outcome = deliver(account, &to, recipients, subject, body, in_reply_to, &permit);
    permit.finish(outcome.is_ok());
    Ok(recipients.iter().map(|r| (r.clone(), outcome.clone())).collect())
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
