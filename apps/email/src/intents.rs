//! What the companion may ask Email to do by name: the seven actions, worded, argued and graded
//! as they always were, each the command its button runs.
//!
//! An action that reaches the mail server is answered once the server's answer has landed
//! (`Settle::Explicit`): what it reports is what the mailbox says afterwards.
//!
//! Setting an account up with a password is deliberately absent. `docs/app-control.md` is
//! explicit that the transcript a mind works in is readable. An action that accepted a password
//! would put a mail credential in it, in the clear, for every caller of `app.describe`
//! afterwards. `save_account` and `test_connection` are therefore not on this surface and never
//! will be. `begin_google_sign_in` is the exception that proves the rule rather than a hole in
//! it: it accepts nothing, carries nothing back, and the credential it ends in never enters this
//! process at all — the mail service holds the token and the app is told an address.

use std::time::Duration;
use yantrik_ipc_contracts::action_kind::ActionKind;

use serde_json::{json, Value};
use yantrik_app::control::{Action, Param};
use yantrik_app::intents::{Args, Intent, Intents, Settle};

use crate::command::{Command, Flag, Pick};
use crate::model::Model;
use crate::Email;

/// How long a caller waits for the mail server's answer: two calls of the ten-second budget,
/// the change and the folder read back after it.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(25);

/// An argument that may arrive as a string or as a number.
///
/// `args["which"].as_str().unwrap_or_default()` is where `which=1` became `""`.
fn arg_text(args: &Args<'_>, name: &str) -> String {
    match &args.raw()[name] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// An action answered when its work has landed, with what the model says then.
fn landed(action: Action, parse: impl Fn(&Args<'_>) -> Command + 'static) -> Intent<Email> {
    Intent::new(action, move |a| Ok(parse(a)))
        .settles(Settle::Explicit { within: ANSWER_WITHIN })
        .reply(|m: &Model| m.answer.clone())
}

pub fn table(table: &mut Intents<Email>) {
    table.add(landed(
        // Every action below is graded explicitly, and none of them is `safe`.
        //
        // `safe` in this OS's ladder is for something that changes nothing and stays on the
        // machine. Every action on this surface reaches a mail server across the network —
        // selecting a folder and searching both do, which is not obvious from their names — and
        // opening a message marks it read out there, which is a change someone else can see.
        // So: `standard` throughout, deliberately, rather than by default.
        //
        // Nothing here is above `standard` because nothing here sends or deletes mail. Anything
        // that did would be `sensitive` at least: mail that has gone cannot be taken back, and a
        // deleted message is not on the server any more. That is why `send`, `delete` and
        // `archive` are not published at all, and why `compose` deliberately stops at a draft.
        Action::new("open_message", "Open a message by row number, subject or sender").kind(ActionKind::Read)
            .risk("standard")
            .arg(Param::text("which").describe(
                "The row number from `messages`, counting from 1 \u{2014} or part of the subject, \
                 the sender's name, or their address",
            )),
        // Accepts a number as well as a string. `which=1` used to arrive as a JSON number,
        // `as_str()` gave `""`, and the answer was `nothing in this folder matches ""` — a
        // search for nothing, reported as if it were what was asked.
        |a| Command::Open(Pick::Named(arg_text(a, "which"))),
    ));
    table.add(landed(
        // Exactly one message, named the way the mail service names it: the folder and the id in
        // it (UIDs are per mailbox), and the account when the caller knows it. A subject or a
        // sender can be on many messages, and a message the person sent is not in the inbox, so
        // the meeting brief's rows open mail by this and never by `open_message`. Graded as
        // `open_message` is: opening marks the message read on the server.
        //
        // The shell's alone (`shell_only`): not published, refused by `app.act` to every caller
        // (the built-in companion runs inside the shell and sends no token, so no judge of the
        // caller could tell it from the person), and run only by `app.press`, which only the
        // shell's own press sends. A Mind that could name a folder and an id could walk a
        // mailbox, each message opening in front of the person and marked read out there.
        Action::new("open_message_id", "Open exactly one message, by the account, folder and id that name it").kind(ActionKind::Read)
            .shell_only()
            .risk("standard")
            .arg(Param::text("folder").describe("The folder the message is in, e.g. INBOX or Sent"))
            .arg(Param::text("message_id").describe("The message's id in that folder"))
            .arg(Param::text("account").optional().describe(
                "The account's address; the message is refused when this app is showing another account",
            )),
        |a| Command::Open(Pick::Exact { account: arg_text(a, "account"), folder: arg_text(a, "folder"), id: arg_text(a, "message_id") }),
    ));
    table.add(landed(
        // It looks local and is not: switching mailbox asks the mail server for that folder's
        // messages.
        Action::new("select_folder", "Switch to another mailbox").kind(ActionKind::Read)
            .risk("standard")
            .arg(Param::text("folder").describe("Folder name, e.g. INBOX, Sent, Archive")),
        |a| Command::SelectFolder(arg_text(a, "folder")),
    ));
    table.add(landed(
        // It changes nothing, and it still leaves the machine: the query goes to the mail server
        // as an IMAP SEARCH. A search that could not be run is a refusal: a mail server that
        // refused the query and a mailbox with no matches are not the same answer.
        // A `send`, not a `read` (#1576, decided): the query is the person's words, typed or chosen by a Mind, and it
        // leaves this machine for the mail server, which is run by the account's provider and is not always
        // the person's own (a shared host, a work server). A read that sends something off the machine is a `send`
        // even where it goes only to the person's own account, because the app cannot tell which it is, and the
        // person can allow it for the session once. The mailbox's own `open_message` stays a read.
        Action::new("search", "Search the mailbox").kind(ActionKind::Send).risk("standard").arg(Param::text("query")),
        |a| Command::SearchFor(arg_text(a, "query")),
    ));
    table.add(landed(
        Action::new("mark_read", "Mark a message as read").kind(ActionKind::Change).risk("standard").arg(
            Param::text("which").describe("Row number, subject or sender; omit for the open message").optional(),
        ),
        // The flag as the mail server reports it after the change, not the row that was asked
        // about. `{"marked": row}` was true of the request and said nothing about the mailbox.
        |a| Command::Mark { pick: Pick::Named(arg_text(a, "which")), flag: Flag::Read, toggle: false },
    ));
    table.add(landed(
        Action::new("flag", "Flag a message").kind(ActionKind::Change).risk("standard").arg(
            Param::text("which").describe("Row number, subject or sender; omit for the open message").optional(),
        ),
        |a| Command::Mark { pick: Pick::Named(arg_text(a, "which")), flag: Flag::Starred, toggle: false },
    ));
    table.add(
        Intent::new(
            Action::new(
                "compose",
                "Open the composer with a draft filled in, when the person asked for a draft. Also when they said no to sending. To send a mail, use the shell's send_mail instead: it asks the person with a card that shows the whole mail, and sends it when they allow it.",
            ).kind(ActionKind::Make)
            .risk("standard")
            .arg(Param::text("to"))
            .arg(Param::text("subject"))
            .arg(Param::text("body")),
            |a| {
                Ok(Command::Compose {
                    to: arg_text(a, "to"),
                    subject: arg_text(a, "subject"),
                    body: arg_text(a, "body"),
                })
            },
        )
        // Sending is not done by this surface: the shell's `send_mail_asked` asks the person with a
        // card that shows the whole mail and sends it after their Allow (#1666), and `compose`'s
        // description says so, so a Mind that is asked to send does not stop at a draft.
        // What it made, and the one press that discards it again: the receipt's (#1545, #1554).
        .reply(|m: &Model| {
            let mut answer = json!({ "drafted": true, "note": "a draft is open for the person to read and send; it has not been sent" });
            if let (Some(a), Some(made)) = (answer.as_object_mut(), crate::take_back::made(m).as_object()) {
                a.extend(made.clone());
            }
            answer
        }),
    );
    table.add(
        landed(
            // The shell's alone (`shell_only`): the take-back a receipt names for a `compose`. Refused by
            // `app.act` to every caller, run only by `app.press`. It discards the one unsent draft it is given.
            Action::new("take_back_draft", "Discard one unsent draft a helper made, by its id").kind(ActionKind::Delete)
                .shell_only()
                .arg(Param::text("id").describe("The id `compose` answered with, as the receipt kept it"))
                .arg(Param::text("key").describe("The key `compose` answered with, which only this app can make")),
            |a| Command::TakeBackDraft { id: arg_text(a, "id"), key: arg_text(a, "key") },
        ),
    );
    table.add(
        Intent::new(
            // The one setup step that can be on this surface, because it is the one that takes
            // no credential: it opens Google's own consent page and stops.
            //
            // `sensitive` rather than `standard`, and the grade is about what it does to the
            // person rather than to the machine. By itself it changes nothing — no account is
            // written, no mailbox is touched, and the flow cannot complete without somebody
            // choosing an account and reading a consent screen that says full access to Gmail.
            // But it puts that screen in front of them, unasked, on their own display, and a
            // consent page a person did not go looking for is exactly the shape of the thing
            // they should not be trained to click through. So it is above `standard`, where a
            // `tool_permission: standard` ceiling refuses it, and the default ceiling allows it.
            //
            // It takes no arguments on purpose. There is nothing to parameterise: the provider
            // is Google because the scope and the servers are Google's, and the address comes
            // from the sign-in rather than from a caller.
            Action::new(
                "begin_google_sign_in",
                "Open Google's sign-in page to add a Gmail account. Cannot finish on its own \u{2014} \
                 the user chooses the account and grants access in their browser.",
            ).kind(ActionKind::Change)
            .risk("sensitive"),
            |_| Ok(Command::SignInWithGoogle),
        )
        // What was observed, which is that a browser was asked to open. Not "signed in": whether
        // this works is decided in a browser by a person, minutes from now, and `describe`
        // carries the answer when it arrives.
        .reply(|_| {
            json!({
                "opened": true,
                "note": "Google's consent page was opened. The user has to choose an account \
                         and allow access; ask describe again for the outcome.",
            })
        }),
    );
}
