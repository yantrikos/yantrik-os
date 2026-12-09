//! One message: opening it, marking it, deleting and archiving it, its thread and its original.
//! Every change names the folder the row was listed from, and every answer is what the server
//! shows afterwards.

use serde_json::json;
use slint::Model as _;
use yantrik_app::mind::fake::FakeMind;
use yantrik_testing::Call;

use super::{act, act_as_the_shell, detail, inbox, listed, message, notice, quiet, start_with, started, state, with_inbox};
use crate::backend::fake::FakeMail;
use crate::command::{Command, Flag, Pick};
use crate::model::OPEN_MESSAGE;

#[test]
fn a_row_pressed_opens_from_its_own_folder_and_is_marked_read_there() {
    let mail = with_inbox().answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <priya@example.com>", false, ""));
    let app = started(&mail);
    app.ui(|ui| ui.invoke_email_selected(0));
    quiet(&app);
    assert_eq!(
        mail.asked_for("email.get_message")[0],
        json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "101" })
    );
    assert_eq!(
        mail.asked_for("email.mark_read")[0],
        json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "101", "read": true })
    );
    let d = app.ui(|ui| ui.get_email_detail());
    assert_eq!(d.id, OPEN_MESSAGE);
    assert_eq!(d.subject, "Lunch on Friday");
    assert_eq!(d.from_name, "Priya R.");
    assert_eq!(d.body, "The text of Lunch on Friday.\nSecond line.");
    assert_eq!(d.attachment_names, "notes.pdf");
    assert_eq!(d.thread_count, 2);
    assert_eq!(app.ui(|ui| ui.get_email_attachments().row_count()), 1);
    // The row lost its dot and the folder one unread, without asking the server again.
    assert!(app.model(|m| m.rows[0].item.is_read));
    assert_eq!(state(&app)["counts"], json!({ "unread": 1, "total": 3 }));
    assert_eq!(state(&app)["open_message"]["body"], "The text of Lunch on Friday.\nSecond line.");
}

/// #1576: `open_message` is declared a `read`, so a caller's open must not mark the message read on the server
/// (that is `mark_read`, a change). The person's own open still does (the test after this one).
#[test]
fn a_callers_open_leaves_the_message_unread() {
    let mail = with_inbox().answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <priya@example.com>", false, ""));
    let app = started(&mail);
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    quiet(&app);
    assert!(mail.asked_for("email.mark_read").is_empty(), "a caller's open changes nothing on the server");
    assert!(!app.model(|m| m.rows[0].item.is_read));
    assert_eq!(state(&app)["open_message"]["body"], "The text of Lunch on Friday.\nSecond line.", "it still reads the message");
}

#[test]
fn the_persons_own_open_marks_the_message_read() {
    let mail = with_inbox().answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <priya@example.com>", false, ""));
    let app = started(&mail);
    app.ui(|ui| ui.invoke_email_selected(0));
    quiet(&app);
    assert_eq!(mail.asked_for("email.mark_read").len(), 1, "the person's open marks it read");
    assert!(app.model(|m| m.rows[0].item.is_read));
}

#[test]
fn a_message_that_will_not_open_or_mark_is_said() {
    let mail = with_inbox().failing("email.get_message", "NO such message");
    let app = started(&mail);
    app.ui(|ui| ui.invoke_email_selected(1));
    quiet(&app);
    assert_eq!(notice(&app), "Could not open that message: NO such message");
    let e = act(&app, "open_message", json!({ "which": "invoice" })).unwrap_err();
    assert_eq!(e, "Could not open that message: NO such message");

    let mail = with_inbox()
        .answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <priya@example.com>", false, ""))
        .failing("email.mark_read", "NO read-only mailbox");
    let app = started(&mail);
    app.ui(|ui| ui.invoke_email_selected(0));
    quiet(&app);
    assert_eq!(notice(&app), "Opened the message; could not mark it read: NO read-only mailbox");
    assert_eq!(state(&app)["counts"], json!({ "unread": 2, "total": 3 }), "nothing changed on the server");
}

#[test]
fn open_message_takes_a_row_number_or_text_and_answers_from_the_message() {
    let app = started(&with_inbox());
    let answer = act(&app, "open_message", json!({ "which": 1 })).unwrap();
    assert_eq!(answer, json!({ "row": 1, "subject": "Lunch on Friday", "from": "Priya R. <priya@example.com>", "read": true }));
    let answer = act(&app, "open_message", json!({ "which": "ananya" })).unwrap();
    assert_eq!(answer["row"], 3);
    let e = act(&app, "open_message", json!({ "which": "9" })).unwrap_err();
    assert_eq!(e, "there is no message 9: this folder is showing 3");
    let e = act(&app, "open_message", json!({ "which": "zebra" })).unwrap_err();
    assert_eq!(e, "nothing in this folder matches \u{201c}zebra\u{201d}");
}

/// The reading pane's buttons act on the message that is open. They used to send the pane's id,
/// which was always 1, and act on whatever the second row of the list was; and a row's id was
/// its place in the whole listing while the lookup used its place in the tab, so under Unread a
/// press on one row acted on another.
#[test]
fn the_toolbar_and_the_rows_act_on_the_message_they_show_under_any_tab() {
    let mail = with_inbox()
        .answering("email.get_message", detail("103", "Kernel review notes", "Ananya S. <ananya@example.com>", true, ""))
        .answering("email.delete_message", json!({}));
    let app = started(&mail);
    app.ui(|ui| ui.invoke_triage_filter(1));
    // Under Unread the rows are 101 and 103; the second is drawn with its own id, 2.
    assert_eq!(listed(&app)[1], (2, "Kernel review notes".to_string()));
    app.ui(|ui| ui.invoke_email_selected(2));
    quiet(&app);
    assert_eq!(mail.asked_for("email.get_message")[0]["message_id"], "103");

    mail.set("email.list_messages", Ok(json!([inbox()[0], inbox()[1]])));
    app.ui(|ui| {
        let id = ui.get_email_detail().id;
        ui.invoke_delete_email(id);
    });
    quiet(&app);
    assert_eq!(mail.asked_for("email.delete_message"), [json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "103" })]);
    assert_eq!(app.ui(|ui| ui.get_email_detail().id), 0, "the pane it was open in is cleared");
    assert_eq!(state(&app)["counts"], json!({ "unread": 1, "total": 2 }));
    assert_eq!(notice(&app), "");

    // The star on a row turns that row's flag round.
    app.ui(|ui| ui.invoke_triage_filter(0));
    app.ui(|ui| ui.invoke_mark_flagged(1));
    quiet(&app);
    assert_eq!(
        mail.asked_for("email.mark_starred")[0],
        json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "102", "starred": false })
    );
}

#[test]
fn mark_read_and_flag_answer_with_the_flag_the_server_shows_afterwards() {
    let mail = with_inbox();
    let app = started(&mail);
    let mut after = inbox();
    after[0]["is_read"] = json!(true);
    mail.set("email.list_messages", Ok(after));
    let answer = act(&app, "mark_read", json!({ "which": 1 })).unwrap();
    assert_eq!(answer, json!({ "row": 1, "subject": "Lunch on Friday", "read": true }));
    assert_eq!(state(&app)["counts"], json!({ "unread": 1, "total": 3 }));

    let answer = act(&app, "flag", json!({ "which": "kernel" })).unwrap();
    assert_eq!(answer, json!({ "row": 3, "subject": "Kernel review notes", "flagged": false }), "what the server says");
    assert_eq!(mail.asked_for("email.mark_starred")[0]["starred"], true);

    // With nothing named, the message that is open.
    let e = act(&app, "flag", json!({})).unwrap_err();
    assert_eq!(e, "no message is open, and none was named");
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    let answer = act(&app, "flag", json!({})).unwrap();
    assert_eq!(answer["subject"], "Lunch on Friday");

    mail.set("email.mark_read", Err("NO read-only".into()));
    let e = act(&app, "mark_read", json!({ "which": 2 })).unwrap_err();
    assert_eq!(e, "Could not mark that message read: NO read-only");
    assert_eq!(notice(&app), e);

    mail.set("email.mark_read", Ok(json!({})));
    mail.set("email.list_messages", Err("BYE".into()));
    let e = act(&app, "mark_read", json!({ "which": 2 })).unwrap_err();
    assert_eq!(e, "The change was made and the folder could not be read back: BYE");
}

#[test]
fn a_delete_the_server_reports_and_does_not_do_is_said() {
    let mail = with_inbox().answering("email.delete_message", json!({}));
    let app = started(&mail);
    app.ui(|ui| ui.invoke_delete_email(0));
    quiet(&app);
    assert_eq!(
        notice(&app),
        "The mail server reported the delete of \u{201c}Lunch on Friday\u{201d} and it is still in INBOX."
    );
    assert_eq!(state(&app)["counts"], json!({ "unread": 2, "total": 3 }), "nothing taken off");

    mail.set("email.delete_message", Err("NO permission".into()));
    app.ui(|ui| ui.invoke_delete_email(0));
    quiet(&app);
    assert_eq!(notice(&app), "Could not delete \u{201c}Lunch on Friday\u{201d}: NO permission");
    // A row that is not there deletes nothing.
    let asked = mail.asked().len();
    app.ui(|ui| ui.invoke_delete_email(-1));
    app.ui(|ui| ui.invoke_delete_email(40));
    quiet(&app);
    assert_eq!(mail.asked().len(), asked);
}

#[test]
fn archive_moves_into_the_accounts_own_archive_and_counts_both_ends() {
    let mail = with_inbox().answering("email.move_message", json!({}));
    let app = started(&mail);
    mail.set("email.list_messages", Ok(json!([inbox()[1], inbox()[2]])));
    app.ui(|ui| ui.invoke_archive_email(0));
    quiet(&app);
    assert_eq!(
        mail.asked_for("email.move_message")[0],
        json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "101", "target_folder": "Archive" })
    );
    let folders = state(&app)["folders"].clone();
    assert_eq!(folders[0]["counts"], json!({ "unread": 1, "total": 2 }));
    assert_eq!(folders[1]["counts"], json!({ "unread": 1, "total": 11 }));
}

#[test]
fn a_message_in_another_folder_is_changed_in_that_folder() {
    let mail = FakeMail::ready()
        .answering("email.list_messages", json!([message("7", "Spam", "Win a prize", "x@example.org", true, false)]))
        .answering("email.mark_starred", json!({}));
    let app = started(&mail);
    app.run(Command::Mark { pick: Pick::Key(0), flag: Flag::Starred, toggle: true });
    quiet(&app);
    assert_eq!(mail.asked_for("email.mark_starred")[0]["folder"], "Spam");
}

#[test]
fn a_thread_message_collapses_by_its_own_place() {
    let app = started(&with_inbox());
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    app.ui(|ui| ui.invoke_toggle_thread_message(1));
    let collapsed = app.model(|m| m.open.as_ref().unwrap().thread.iter().map(|t| t.is_collapsed).collect::<Vec<_>>());
    assert_eq!(collapsed, [true, false]);
}

#[test]
fn the_original_reaches_the_browser_without_its_remote_images() {
    let html = "<p>Hi</p><img src=\"https://track.example/open.gif\"><img src=\"cid:logo\">";
    let mail = with_inbox().answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <p@example.com>", true, html));
    let app = started(&mail);
    app.run(Command::OpenOriginal);
    assert_eq!(notice(&app), "There is no message open with an HTML original.");
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    assert!(app.ui(|ui| ui.get_email_detail().has_html));
    app.run(Command::OpenOriginal);
    quiet(&app);
    let opened = mail.opened();
    assert_eq!(opened.len(), 1);
    let file = std::path::PathBuf::from(&opened[0]);
    assert_eq!(file, app.paths().cache_dir().join("101.html"), "in the app's cache, named for the message");
    let written = std::fs::read_to_string(&file).unwrap();
    assert!(!written.contains("track.example") && written.contains("cid:logo"), "{written}");
    assert_eq!(notice(&app), crate::state::original_opened_note(1));

    let mail = with_inbox()
        .answering("email.get_message", detail("101", "Lunch on Friday", "Priya R. <p@example.com>", true, html))
        .no_browser("xdg-open exited 3");
    let app = started(&mail);
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    app.run(Command::OpenOriginal);
    quiet(&app);
    assert!(notice(&app).ends_with("but the browser could not be opened: xdg-open exited 3"), "{}", notice(&app));
}

/// Review M2 (#920): the toolbar's Delete on a message opened in INBOX, pressed while Archive is
/// on screen, deletes it in INBOX, reads INBOX back, counts INBOX, and leaves Archive's rows as
/// they are. Archive holds a message with the same UID, as mailboxes do.
#[test]
fn the_toolbar_deletes_an_open_message_from_another_folder_in_that_folder() {
    let mail = with_inbox().answering("email.delete_message", json!({}));
    mail.set_for("email.list_messages", "Archive", Ok(json!([message("101", "Archive", "Old minutes", "Ravi K. <ravi@example.com>", true, false)])));
    let app = started(&mail);
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    act(&app, "select_folder", json!({ "folder": "Archive" })).unwrap();
    mail.set_for("email.list_messages", "INBOX", Ok(json!([inbox()[1], inbox()[2]])));
    app.ui(|ui| {
        let id = ui.get_email_detail().id;
        ui.invoke_delete_email(id);
    });
    quiet(&app);
    assert_eq!(mail.asked_for("email.delete_message"), [json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "101" })]);
    assert_eq!(notice(&app), "");
    assert_eq!(app.ui(|ui| ui.get_email_detail().id), 0, "the pane it was open in is cleared");
    let folders = state(&app)["folders"].clone();
    assert_eq!(folders[0]["counts"], json!({ "unread": 2, "total": 2 }), "INBOX lost it");
    assert_eq!(folders[1]["counts"], json!({ "unread": 0, "total": 10 }), "Archive did not");
    assert_eq!(listed(&app), [(0, "Old minutes".to_string())], "Archive's rows are still on screen");
}

/// Review M2 (#920): the toolbar's star on a message opened in another folder follows the
/// server's answer, so it can be taken off again.
#[test]
fn the_toolbar_star_on_an_open_message_from_another_folder_can_be_taken_off() {
    let mail = with_inbox();
    mail.set_for("email.list_messages", "Archive", Ok(json!([])));
    let app = started(&mail);
    act(&app, "open_message", json!({ "which": 1 })).unwrap();
    act(&app, "select_folder", json!({ "folder": "Archive" })).unwrap();
    let mut starred = inbox();
    starred[0]["is_starred"] = json!(true);
    mail.set_for("email.list_messages", "INBOX", Ok(starred));
    let star = |app: &yantrik_testing::TestApp<crate::Email>| {
        app.ui(|ui| {
            let id = ui.get_email_detail().id;
            ui.invoke_mark_flagged(id);
        });
        quiet(app);
    };
    star(&app);
    assert!(app.ui(|ui| ui.get_email_detail().is_flagged), "the pane's star is on");
    mail.set_for("email.list_messages", "INBOX", Ok(inbox()));
    star(&app);
    let asked: Vec<(String, bool)> = mail
        .asked_for("email.mark_starred")
        .iter()
        .map(|p| (p["folder"].as_str().unwrap_or_default().to_string(), p["starred"].as_bool().unwrap_or_default()))
        .collect();
    assert_eq!(asked, [("INBOX".to_string(), true), ("INBOX".to_string(), false)]);
    assert!(!app.ui(|ui| ui.get_email_detail().is_flagged), "and off again");
    assert_eq!(notice(&app), "");
}

/// Review M3 (#920): a change's read-back of INBOX that lands after Archive has been opened does
/// not paint INBOX's rows under Archive's name.
#[test]
fn a_read_back_of_a_folder_no_longer_on_screen_does_not_paint_over_it() {
    let mail = with_inbox().answering("email.delete_message", json!({}));
    mail.set_for("email.list_messages", "Archive", Ok(json!([message("201", "Archive", "Old minutes", "Ravi K. <ravi@example.com>", true, false)])));
    let app = started(&mail);
    app.ui(|ui| ui.invoke_folder_clicked(1));
    app.ui(|ui| ui.invoke_delete_email(0));
    mail.set_for("email.list_messages", "INBOX", Ok(json!([inbox()[1], inbox()[2]])));
    quiet(&app);
    assert_eq!(state(&app)["folder"], "Archive");
    assert_eq!(listed(&app), [(0, "Old minutes".to_string())]);
    assert_eq!(notice(&app), "");
    assert_eq!(state(&app)["folders"][0]["counts"], json!({ "unread": 1, "total": 2 }), "INBOX is the folder counted");
}

/// The meeting brief opens a message by where it is, not by what it says. `open_message` is a
/// picker over the folder on screen: a subject found in several messages opens the first, a
/// number opens a row, and a message in Sent is not found from the inbox.
#[test]
fn open_message_id_opens_exactly_that_message_from_any_folder() {
    let decoy = message("101", "INBOX", "Q4 numbers v2", "Priya R. <priya@example.com>", false, false);
    let mail = with_inbox()
        .answering("email.list_messages", json!([decoy]))
        .answering("email.get_message", detail("900", "Q4 numbers", "You <you@example.com>", true, ""));
    let app = started(&mail);
    let answer = act_as_the_shell(&app, "open_message_id", json!({ "folder": "Sent", "message_id": "900", "account": "YOU@example.com" })).unwrap();
    assert_eq!(answer["subject"], "Q4 numbers");
    assert_eq!(
        mail.asked_for("email.get_message"),
        [json!({ "account_id": "acct-1", "folder": "Sent", "message_id": "900" })],
        "the message in Sent, and not the decoy that shares most of its subject in the inbox"
    );
    assert_eq!(state(&app)["open_message"]["subject"], "Q4 numbers");
}

#[test]
fn open_message_id_refuses_another_account_and_says_when_the_message_is_not_there() {
    let mail = with_inbox();
    let app = started(&mail);
    let e = act_as_the_shell(&app, "open_message_id", json!({ "folder": "Sent", "message_id": "900", "account": "other@example.org" })).unwrap_err();
    assert!(e.contains("other@example.org"), "{e}");
    assert!(mail.asked_for("email.get_message").is_empty(), "nothing was opened for another account");
    let e = act_as_the_shell(&app, "open_message_id", json!({ "folder": "", "message_id": "900" })).unwrap_err();
    assert!(e.contains("folder"), "{e}");
    let failing = with_inbox().failing("email.get_message", "NO such message");
    let app = started(&failing);
    let e = act_as_the_shell(&app, "open_message_id", json!({ "folder": "Sent", "message_id": "900" })).unwrap_err();
    assert_eq!(e, "Could not open that message: NO such message", "the app's answer is the card's line");
}

/// The exact open is the shell's press and nobody's `app.act`. `app.act` refuses it whoever sends
/// it, the shell's own process included (the built-in companion runs in that process and sends no
/// token); `app.press` runs it for the shell only, and refuses an agent, `yos` and a caller nobody
/// could identify. Nothing is asked of the mail server by any refused call: a Mind that could walk
/// folder and id would open, and mark read, whatever it liked.
#[test]
fn open_message_id_is_the_shells_press_and_nobody_elses() {
    let mail = with_inbox().answering("email.get_message", detail("900", "Q4 numbers", "You <you@example.com>", true, ""));
    let app = started(&mail);
    let args = json!({ "folder": "Sent", "message_id": "900" });
    let refused = |call: Call| app.act_as(call).map(|_| ()).unwrap_err();
    let by_act: Vec<String> = [
        // The shell's own process through `app.act`: the companion's `app_action`, a recipe, a
        // notification button's relay all arrive like this.
        Call::new("open_message_id", args.clone()).as_the_shell(),
        Call::new("open_message_id", args.clone()).as_the_shell().as_agent("mind-1"),
        Call::new("open_message_id", args.clone()).as_yos(),
        Call::new("open_message_id", args.clone()),
    ]
    .into_iter()
    .map(refused)
    .collect();
    let absent = refused(Call::new("open_nothing", args.clone()).as_the_shell());
    for e in &by_act {
        assert_eq!(e.replace("open_message_id", "NAME"), absent.replace("open_nothing", "NAME"), "said as an action that is not there");
    }
    for call in [
        Call::new("open_message_id", args.clone()).as_the_shell().as_agent("mind-1").pressed(),
        Call::new("open_message_id", args.clone()).as_yos().pressed(),
        Call::new("open_message_id", args.clone()).pressed(),
        Call::new("open_message", json!({ "which": "1" })).as_the_shell().pressed(),
    ] {
        let e = refused(call);
        assert!(e.starts_with("there is nothing to press"), "{e}");
    }
    quiet(&app);
    assert!(mail.asked_for("email.get_message").is_empty(), "nothing was read, and so nothing was marked read");
    assert!(act_as_the_shell(&app, "open_message_id", args).is_ok(), "the shell's own press still opens it");
    assert_eq!(mail.asked_for("email.get_message").len(), 1);
}

/// The press that starts Email is the first thing it is asked. The app does not know its account
/// until its first look lands; an exact open made before that must not be refused as "another
/// account", and must read and mark the message in the account the mail service has.
#[test]
fn an_exact_open_before_the_first_look_has_landed_opens_the_message() {
    let mail = with_inbox().answering("email.get_message", detail("900", "Slides for Friday", "Maya <maya@example.com>", false, ""));
    let (app, _) = start_with(&mail, FakeMind::new());
    let args = json!({ "folder": "INBOX", "message_id": "900", "account": "YOU@example.com" });
    let answer = act_as_the_shell(&app, "open_message_id", args).unwrap();
    assert_eq!(answer["subject"], "Slides for Friday");
    assert_eq!(
        mail.asked_for("email.get_message"),
        [json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "900" })]
    );
    assert_eq!(
        mail.asked_for("email.mark_read")[0],
        json!({ "account_id": "acct-1", "folder": "INBOX", "message_id": "900", "read": true }),
        "read in the account that was found, not in an account of \"\""
    );
}

#[test]
fn a_cold_exact_open_still_refuses_another_account() {
    let mail = with_inbox();
    let (app, _) = start_with(&mail, FakeMind::new());
    let args = json!({ "folder": "INBOX", "message_id": "900", "account": "other@example.org" });
    let e = act_as_the_shell(&app, "open_message_id", args).unwrap_err();
    assert!(e.contains("other@example.org") && e.contains("you@example.com"), "{e}");
    assert!(mail.asked_for("email.get_message").is_empty());
}
