//! What the mail app logs of a message it deleted, moved or failed to: what failed and of which kind, never the subject,
//! the folder or a word the server said (#2174). The person still reads the full text on the screen.

use std::sync::Mutex;

use serde_json::json;

use super::{message, notice, quiet, started, with_inbox};

/// In the subject of the messages here, and in what the fake server says: no other test uses it.
const MARK: &str = "ZZMARKERZZ";

/// The app answers on the one UI thread of the tests, so these listen to every thread; one at a time, so that the
/// lines of the one are not the lines of the other.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn mine() -> Vec<serde_json::Value> {
    vec![
        message("101", "INBOX", &format!("{MARK} first"), "Priya R. <priya@example.com>", false, false),
        message("102", "INBOX", &format!("{MARK} second"), "Billing <billing@example.net>", true, false),
    ]
}

fn caught<'a>(lines: &'a [String], words: &str) -> &'a String {
    lines.iter().find(|l| l.contains(words)).unwrap_or_else(|| panic!("no line said `{words}`: {lines:?}"))
}

#[test]
fn a_delete_that_fails_logs_its_kind_and_the_screen_keeps_the_words() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mail = with_inbox().answering("email.list_messages", json!(mine())).failing("email.delete_message", &format!("NO {MARK} permission"));
    let app = started(&mail);
    let heard = yantrik_log_catch::everywhere();
    app.ui(|ui| ui.invoke_delete_email(0));
    quiet(&app);
    let lines = heard.lines();
    assert!(notice(&app).contains(MARK), "the person reads the full text: {}", notice(&app));
    let line = caught(&lines, "delete failed");
    assert!(line.contains("kind="), "{line}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}

#[test]
fn a_delete_and_a_move_that_work_log_no_subject_and_no_folder() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mail = with_inbox().answering("email.list_messages", json!(mine())).answering("email.delete_message", json!({})).answering("email.move_message", json!({}));
    let app = started(&mail);
    let heard = yantrik_log_catch::everywhere();
    mail.set("email.list_messages", Ok(json!([mine()[1]])));
    app.ui(|ui| ui.invoke_archive_email(0));
    quiet(&app);
    mail.set("email.list_messages", Ok(json!([])));
    app.ui(|ui| ui.invoke_delete_email(0));
    quiet(&app);
    let lines = heard.lines();
    caught(&lines, "message moved");
    caught(&lines, "message deleted");
    assert!(!lines.join("\n").contains(MARK), "the subject is in the log: {lines:?}");
    assert!(!caught(&lines, "message moved").contains("Archive"), "the folder is in the log: {lines:?}");
}

#[test]
fn a_notice_on_the_screen_is_logged_by_kind_and_not_by_its_words() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mail = with_inbox().answering("email.list_messages", json!(mine())).failing("email.move_message", &format!("NO {MARK} timed out"));
    let app = started(&mail);
    let heard = yantrik_log_catch::everywhere();
    app.ui(|ui| ui.invoke_archive_email(0));
    quiet(&app);
    let lines = heard.lines();
    assert!(notice(&app).contains(MARK), "the person reads the full text");
    assert!(caught(&lines, "archive failed").contains("kind=\"timed out\""), "{lines:?}");
    assert!(!lines.join("\n").contains(MARK), "the log: {lines:?}");
}

#[test]
fn the_kind_comes_from_the_error_and_not_from_the_subject_in_the_sentence() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let titled = vec![message("101", "INBOX", "Session timeout policy", "Priya R. <priya@example.com>", false, false)];
    let mail = with_inbox().answering("email.list_messages", json!(titled)).failing("email.delete_message", &format!("NO {MARK} not possible"));
    let app = started(&mail);
    let heard = yantrik_log_catch::everywhere();
    app.ui(|ui| ui.invoke_delete_email(0));
    quiet(&app);
    let lines = heard.lines();
    assert!(notice(&app).contains("Session timeout policy"), "the person reads the subject: {}", notice(&app));
    let line = caught(&lines, "delete failed");
    assert!(line.contains("kind=\"other\"") && line.contains("step=\"call\""), "{line}");
    caught(&lines, "email: a notice was shown");
    assert!(!lines.join("\n").contains("timed out") && !lines.join("\n").contains("Session"), "the log: {lines:?}");
}
