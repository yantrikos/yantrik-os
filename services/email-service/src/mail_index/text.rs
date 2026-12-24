//! The text of one indexed mail, for the shell's judge (design 4.3): read once, answered, dropped.
//! Nothing of it is stored or logged, and the mail stays unread on the server.

use yantrik_ipc_contracts::email::{mail_key, TextForJudge};
use yantrik_service_sdk::ServiceError;

use super::source::parse_headers;
use super::{err, MailAdapter};
use crate::accounts::Account;

/// How much of a mail is asked of the server, in bytes. Attachments mostly come after the text.
pub const MAX_RAW: u32 = 256 * 1024;

/// How much of a page is turned into text: deeply nested markup takes seconds beyond this.
const MAX_HTML: usize = 60_000;

/// What a mail says, and whether that is all of it.
#[derive(Default)]
struct Said {
    plain: Vec<String>,
    pages: Vec<String>,
    /// A part could not be read, or was left out.
    partly: bool,
}

/// Every text and page of the mail but the files attached to it. The depth is bounded by `parse_mail`.
fn gather(part: &mailparse::ParsedMail, said: &mut Said) {
    for p in &part.subparts {
        gather(p, said);
    }
    if !part.subparts.is_empty() {
        return;
    }
    if part.get_content_disposition().disposition == mailparse::DispositionType::Attachment {
        // Left out, and some programs show it below the mail all the same.
        said.partly |= part.ctype.mimetype.starts_with("text/");
        return;
    }
    let to = match part.ctype.mimetype.as_str() {
        "text/plain" => &mut said.plain,
        "text/html" => &mut said.pages,
        // An invitation is not read here, and it is not nothing.
        "text/calendar" => {
            said.partly = true;
            return;
        }
        _ => return,
    };
    match part.get_body() {
        Ok(text) => to.push(text),
        Err(_) => said.partly = true,
    }
}

fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase)
}

/// All a mail says to whoever reads it, in whichever program: its plain parts, and of its pages every line
/// with a word the plain parts do not have. A mail may say "nothing to do" in one and "please pay" in the
/// other. `true` beside it: something of the mail is not in there.
fn body_of(raw: &[u8]) -> (String, bool) {
    let Ok(parsed) = crate::parse_mail(raw) else { return (String::new(), true) };
    let mut said = Said::default();
    gather(&parsed, &mut said);
    let mut body = said.plain.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    let mut has: std::collections::HashSet<String> = words(&body).collect();
    let mut left = MAX_HTML;
    for page in &said.pages {
        let mut end = page.len().min(left);
        while !page.is_char_boundary(end) {
            end -= 1;
        }
        said.partly |= end < page.len();
        left -= end;
        let read = yantrik_email_text::readable_text_checked(&page[..end]);
        said.partly |= read.cut;
        for line in read.text.lines().filter(|l| !l.trim().is_empty()) {
            let new: Vec<String> = words(line).filter(|w| !has.contains(w)).collect();
            if !new.is_empty() {
                body.push('\n');
                body.push_str(line.trim());
                has.extend(new);
            }
        }
    }
    let body = body.trim().to_string();
    // Nothing came out though something is there: that is not an empty mail.
    let hidden = body.is_empty() && (!parsed.subparts.is_empty() || parsed.get_body_raw().map_or(true, |b| !b.trim_ascii().is_empty()));
    (body, said.partly || hidden)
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
        let (body, partly) = body_of(&raw);
        Ok(TextForJudge::Text { subject: head.subject, body, cut: partly || m.size > MAX_RAW })
    }
}

#[cfg(test)]
mod tests {
    use super::body_of;

    fn parts(list: &[(&str, &str)]) -> Vec<u8> {
        let mut raw = String::from("Subject: s\r\nContent-Type: multipart/alternative; boundary=b\r\n");
        for (head, body) in list {
            raw += &format!("\r\n--b\r\nContent-Type: {head}\r\n\r\n{body}");
        }
        (raw + "\r\n--b--\r\n").into_bytes()
    }
    const PAY: &str = "<p>Please pay EUR 86.40 by Friday.</p>";

    #[test]
    fn a_mail_cannot_say_one_thing_in_one_part_and_another_in_the_next() {
        let (body, partly) = body_of(&parts(&[("text/plain", "There is nothing to do this week."), ("text/html", PAY)]));
        assert!(body.contains("nothing to do") && body.contains("pay EUR 86.40") && !partly, "{body}");
        let (body, _) = body_of(&parts(&[("text/plain", "Hello."), ("text/plain", "Please pay EUR 86.40.")]));
        assert!(body.contains("Hello.") && body.contains("86.40"), "{body}");
        let (body, _) = body_of(&parts(&[("text/plain", "Please pay EUR 86.40 by Friday."), ("text/html", PAY)]));
        assert_eq!(body, "Please pay EUR 86.40 by Friday.", "the same words are not sent twice");
        let (body, _) = body_of(&parts(&[("text/html", PAY)]));
        assert!(body.contains("86.40"));
    }

    #[test]
    fn what_could_not_be_read_is_said_and_never_passes_for_an_empty_mail() {
        for (list, why) in [
            (vec![("text/calendar", "BEGIN:VCALENDAR")], "an invitation"),
            (vec![("image/png", "xx")], "only a picture"),
            (vec![("text/plain\r\nContent-Transfer-Encoding: base64", "!!!!!")], "broken"),
        ] {
            let (body, partly) = body_of(&parts(&list));
            assert!(body.is_empty() && partly, "{why}: {body}");
        }
        assert_eq!(body_of(b"Subject: s\r\n\r\n"), (String::new(), false), "this one is empty");
        let long = format!("<p>{}</p>", "word ".repeat(20_000));
        assert!(body_of(&parts(&[("text/html", &long)])).1, "a page read in part");
        let (body, partly) = body_of(&parts(&[("text/plain", "See the file."), ("text/plain\r\nContent-Disposition: attachment; filename=a.txt", "secret plan")]));
        assert_eq!((body.as_str(), partly), ("See the file.", true), "a file is not what the mail says, and it is not hidden either");
    }

    /// Review of #1935: `mailparse` overflowed the stack on this, which ended the whole service.
    #[test]
    fn a_mail_of_parts_in_parts_does_not_end_the_service() {
        let deep = |levels: usize| {
            let mut raw = String::from("Subject: s\r\n");
            for i in 0..levels {
                raw += &format!("CONTENT-Type: multipart/mixed; boundary=b{i:05}\r\n\r\n--b{i:05}\r\n");
            }
            (raw + "\r\ndeep").into_bytes()
        };
        // A thread with the stack the service's have.
        let run = |raw: Vec<u8>| std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(move || body_of(&raw)).unwrap().join().unwrap();
        assert_eq!(run(deep(5000)), (String::new(), true));
        run(deep(yantrik_email_text::MAX_PARTS));
        let e = crate::parse_mail(&deep(5000)).err().expect("refused");
        assert!(e.message.contains("too many parts"));
    }

    /// Review of #1935: a page read as its bare words, because it could not be rendered, is not all of the mail.
    #[test]
    fn a_page_that_could_not_be_rendered_makes_the_mail_cut() {
        let nested = format!("<p>Please pay EUR 86.40.</p>{}end{}", "<dl><dd>".repeat(1000), "</dd></dl>".repeat(1000));
        let run = |html: String| std::thread::Builder::new().stack_size(2 * 1024 * 1024).spawn(move || body_of(&parts(&[("text/html", &html)]))).unwrap().join().unwrap();
        let (body, partly) = run(nested);
        assert!(partly && body.contains("86.40"), "{body}");
        assert!(!run("<p>Please pay EUR 86.40.</p>".into()).1, "an ordinary page is whole");
    }

    #[test]
    fn a_mail_cut_in_the_middle_of_a_part_still_gives_its_start() {
        let raw = b"Subject: s\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nCan you call me?\r\n--b\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK";
        assert!(body_of(raw).0.contains("Can you call me?"));
    }
}
