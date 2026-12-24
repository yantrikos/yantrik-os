//! The text of one indexed mail, for the shell's judge (design 4.3): read once, answered, dropped.
//! Nothing of it is stored or logged, and the mail stays unread on the server.

use yantrik_ipc_contracts::email::{mail_key, TextForJudge};
use yantrik_service_sdk::ServiceError;

use super::source::parse_headers;
use super::{err, MailAdapter};
use crate::accounts::Account;

/// How much of a mail is asked of the server, in bytes. Attachments mostly come after the text.
pub const MAX_RAW: u32 = 256 * 1024;

/// What the reading pane would show. Where the plain part is a mere stub beside a longer HTML part ("your
/// program cannot show this mail"), both, so that a mail cannot say one thing here and another there.
fn body_of(raw: &[u8]) -> String {
    let Ok(parsed) = mailparse::parse_mail(raw) else { return String::new() };
    let (mut text, mut html, mut attachments) = (String::new(), String::new(), Vec::new());
    crate::extract_parts(&parsed, &mut text, &mut html, &mut attachments);
    let shown = crate::plain_body(&text, &html);
    if text.is_empty() || html.is_empty() {
        return shown;
    }
    let other = yantrik_email_text::readable_text(&html);
    if other.chars().count() > 2 * shown.chars().count() {
        return format!("{shown}\n\n{other}");
    }
    shown
}

impl MailAdapter {
    /// `key` is [`mail_key`] of the signal's id. `Gone`: the mail cannot be read for sure as the one the
    /// index knows (deleted, moved, renumbered, its account taken out).
    pub(super) fn text(
        &self,
        key: &str,
        accounts: &[Account],
        resolve: &dyn Fn(&str) -> Result<Account, ServiceError>,
    ) -> Result<TextForJudge, ServiceError> {
        let broken = |e: rusqlite::Error| err(format!("mail index: {e}"));
        let Some(db) = self.open_if_on()? else { return Ok(TextForJudge::Disabled) };
        let began = db.state().map_err(broken)?;
        let Some(m) = db.find(|id| mail_key(id) == key).map_err(broken)? else { return Ok(TextForJudge::Gone) };
        let Some(listed) = accounts.iter().find(|a| a.id == m.account) else { return Ok(TextForJudge::Gone) };
        let full = resolve(&m.account)?;
        if !full.is_the_same_mailbox(listed) {
            return Ok(TextForJudge::Gone);
        }
        // The account's own address never goes into an error's text.
        let hide = |e: String| err(e.replace(&full.email, "<account>"));
        let mut src = self.connector.open(&full).map_err(hide)?;
        if src.select(&m.mailbox).map_err(hide)?.uidvalidity != m.uidvalidity {
            return Ok(TextForJudge::Gone);
        }
        let Some(raw) = src.raw(m.uid, MAX_RAW).map_err(hide)? else { return Ok(TextForJudge::Gone) };
        let head = parse_headers(m.uid, String::new(), 0, 0, &raw);
        if head.message_id != m.message_id {
            return Ok(TextForJudge::Gone);
        }
        // Switched off, or reset, while the server answered: what was read is dropped.
        if db.state().map_err(broken)? != began {
            return Ok(TextForJudge::Disabled);
        }
        Ok(TextForJudge::Text { subject: head.subject, body: body_of(&raw), cut: m.size > MAX_RAW })
    }
}

#[cfg(test)]
mod tests {
    use super::body_of;

    fn both(plain: &str, html: &str) -> String {
        body_of(
            format!(
                "Subject: s\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\n{plain}\r\n--b\r\nContent-Type: text/html\r\n\r\n{html}\r\n--b--\r\n"
            )
            .as_bytes(),
        )
    }

    #[test]
    fn a_stub_beside_a_longer_page_does_not_hide_the_page() {
        let page = "<p>Please pay EUR 86.40 for the pump hire by 2 January. Thank you very much.</p>";
        let got = both("See the page.", page);
        assert!(got.contains("See the page.") && got.contains("EUR 86.40"), "{got}");
        let same = both("Please pay EUR 86.40 for the pump hire by 2 January. Thank you very much.", page);
        assert_eq!(same.matches("86.40").count(), 1, "{same}");
    }

    #[test]
    fn a_mail_cut_in_the_middle_of_a_part_still_gives_its_start() {
        let raw = b"Subject: s\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nCan you call me?\r\n--b\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK";
        assert!(body_of(raw).contains("Can you call me?"));
    }
}
