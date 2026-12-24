//! Notifications contract — the one store every notification on this machine lands in.
//!
//! ## What this used to be
//!
//! A `Notification` struct with `icon`, `source_app` and a `timestamp` string, plus a
//! `NotificationService` trait that nothing on this machine implemented and nothing called. The
//! struct was used by exactly one file — the service's own `main.rs` — and the trait by none, so
//! the "contract" named one side of a conversation that had no other side.
//!
//! It is a contract now because there are several senders: the shell, our own apps, the calendar
//! service's reminder thread, `yos notify`, and every ordinary Linux program through
//! `org.freedesktop.Notifications`. They all build the same request and the store parses it once.
//!
//! ## Why every field is bounded
//!
//! Anything on the machine can post here, including programs we did not write and did not test.
//! A 10 MB body from a misbehaving web page would be written to disk, read back at every start
//! and drawn into a toast. So the store truncates on the way in — see [`clamp`] and the `MAX_*`
//! constants — and the bound is part of the contract rather than a defensive check the service
//! might forget, because the freedesktop path cannot refuse: the spec has no error reply for
//! "too long", and refusing would make our desktop the one where `notify-send` mysteriously
//! fails.

use serde::{Deserialize, Serialize};

pub mod notice;
pub mod opt_in;
pub mod prepared;
pub mod question;

// ── Methods ─────────────────────────────────────────────────────────────────────────────────

/// Post a notification. Params: [`AddRequest`]. Answers the stored [`Notification`].
pub const ADD: &str = "notifications.add";
/// Everything the store holds that is not dismissed, newest first. Answers `Vec<Notification>`.
pub const LIST: &str = "notifications.list";
/// What changed since a revision. Params: `{ revision: u64 }`. Answers [`Since`].
pub const SINCE: &str = "notifications.since";
/// Dismiss one. Params: `{ id }`.
pub const DISMISS: &str = "notifications.dismiss";
/// Dismiss everything currently showing. Params: `{}`.
pub const DISMISS_ALL: &str = "notifications.dismiss_all";
/// Mark one — or, with no `id`, everything — as read. Params: `{ id? }`.
pub const MARK_READ: &str = "notifications.mark_read";
/// Invoke an action a notification published. Params: `{ id, action_id }`.
pub const ACTION: &str = "notifications.action";
/// What the person said about a notice: a feedback button. Params: `{ id, kind }`. Desktop only.
pub const NOTICE_FEEDBACK: &str = "notifications.notice_feedback";
/// The shell showed a notice, or opened its button. Params: `{ id, shown_as?, opened? }`.
/// Desktop only.
pub const NOTICE_SHOWN: &str = "notifications.notice_shown";
/// The feedback waiting for one harness, after acknowledging what it has read. Params:
/// `{ harness, ack? }`. Answers `{ notice_feedback: [Feedback] }`. Desktop only: the harness
/// host asks on the harness's behalf, and feedback goes to nobody else.
pub const NOTICE_FEEDBACK_POLL: &str = "notifications.notice_feedback_poll";
/// The person's initiative settings. Answers [`notice::Initiative`].
pub const INITIATIVE: &str = "notifications.initiative";
/// Change them. Params: `{ quiet? , family?, setting?, quiet_hours? }`. Desktop only.
pub const INITIATIVE_SET: &str = "notifications.initiative_set";
/// Forget which account and program a harness id belongs to, so the next notice under it binds
/// it afresh. Params: `{ harness }`. Answers `{ forgotten: bool }`. Desktop only: the person
/// presses Forget in Settings → Harnesses → Initiative.
pub const NOTICE_UNBIND: &str = "notifications.notice_unbind";
/// The meeting brief is ready. Params: `{ event_id, title, start }` (start in unix seconds).
/// The service makes the calendar's notice for it and grants the interrupt itself, as for the
/// calendar's own reminders; the shell never toasts a brief. Answers as a notice post does.
/// Desktop only.
pub const NOTICE_BRIEF: &str = "notifications.notice_brief";
/// "Prepare for what's next": the desktop found an event soon and a note about it with things
/// still to do. Params: `{ event_id, title, start, note_title, open_items, why, ask }`. The service
/// makes the card (an interrupt it grants itself, within the day's two) and answers as a notice
/// post does. Nothing is posted when the moment is switched off. Desktop only.
pub const NOTICE_PREPARE: &str = "notifications.notice_prepare";
/// "Prepare for me" left something: the OS researched an item and made first drafts. Params:
/// `{ item_id, line, folder, summary, why, missing }` (`line`: "Prepared for 'X': shot list, script, 5
/// sources"; `folder`: an absolute path under `~/Documents/Prepared`). The service makes one card
/// per item, with Open summary (when `summary` is true), Open folder and Discard, and answers as a notice post does. Nothing
/// is posted when Prepare for me is off. Desktop only.
pub const NOTICE_PREPARED: &str = "notifications.notice_prepared";
/// A mail that matters, judged at home by a model the person allowed: one card for a thread, or the day's one
/// summary of the rest. Params: `{ kind: "card", thread, title, why, interrupt }` or
/// `{ kind: "more", id, supersedes?, title, body }`. The titles and reasons are sentences made by the shell's
/// plain code from a closed list, and counts: never a word of a mail. The service makes the card and grants its
/// attention itself (an interrupt only within the day's two), answers as a notice post does, and shows a mind
/// only that the card exists. Desktop only.
pub const NOTICE_MAIL: &str = "notifications.notice_mail";
/// The shell asks the store to post a Questions card ("How did the interview go?", #1761). Only
/// the desktop may call it.
pub const NOTICE_QUESTION: &str = "notifications.notice_question";

// ── Bounds ──────────────────────────────────────────────────────────────────────────────────

/// Longest title kept. A title is one line in a toast; past this it is elided on screen anyway.
pub const MAX_TITLE: usize = 200;
/// Longest body kept. Two or three paragraphs — enough for a real message, not a log dump.
pub const MAX_BODY: usize = 2_000;
/// Longest sender name kept.
pub const MAX_APP: usize = 64;
/// Most actions kept on one notification. The toast draws them in a row; four is the row.
pub const MAX_ACTIONS: usize = 4;
/// Longest action id kept.
pub const MAX_ACTION_ID: usize = 64;
/// Longest action label kept. A button, not a sentence.
pub const MAX_ACTION_LABEL: usize = 48;
/// Longest picture path kept: a path, not a payload.
pub const MAX_IMAGE_PATH: usize = 512;
/// How many notifications the store keeps. Oldest are dropped first.
pub const MAX_STORED: usize = 500;
/// How long a dismissed notification is kept before it is pruned. A week, so "what did that
/// installer say on Tuesday" is still answerable and the file does not grow forever.
pub const DISMISSED_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// Cut a string to `max` characters — characters, not bytes, so this cannot split a UTF-8
/// sequence and write a file that will not parse. Appends nothing: an elision marker in stored
/// data is a lie about what the sender said, and the UI elides for display on its own.
pub fn clamp(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    s.chars().take(max).collect()
}

// ── Types ───────────────────────────────────────────────────────────────────────────────────

/// How loud a notification is. The word is lowercase on the wire because that is what
/// `notify-send --urgency=` uses, what `yos notify` takes, and what the shell's describe prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

impl Urgency {
    /// The short word, for a view or a log line.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }

    /// Parse the word, anything unrecognised being `normal`.
    ///
    /// Deliberately total. This reads user input from `yos notify --urgency`, from an app's
    /// one-liner and from a JSON-RPC caller; the alternative to a default is refusing to deliver
    /// a notification because somebody typed "high", which loses the message to protect a field.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "0" => Self::Low,
            "critical" | "urgent" | "2" => Self::Critical,
            _ => Self::Normal,
        }
    }

    /// The freedesktop `urgency` hint byte (spec 1.2 §1.3): 0 low, 1 normal, 2 critical.
    pub fn from_hint_byte(b: u8) -> Self {
        match b {
            0 => Self::Low,
            2 => Self::Critical,
            _ => Self::Normal,
        }
    }

    /// The same byte going out, for `GetCapabilities` consumers and for the shell's toast code,
    /// which has drawn urgency as 0/1/2 since before any of this existed.
    pub fn hint_byte(self) -> u8 {
        match self {
            Self::Low => 0,
            Self::Normal => 1,
            Self::Critical => 2,
        }
    }
}

/// Where a notification came in from. Not the same thing as `app`: `app` is who is speaking,
/// this is which door they came through, and it is the difference between "Chromium said this
/// over D-Bus" and "our download manager called the service".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Posted through `notifications.add` by something of ours.
    #[default]
    Yantrik,
    /// Arrived over `org.freedesktop.Notifications`.
    Freedesktop,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Yantrik => "yantrik",
            Self::Freedesktop => "freedesktop",
        }
    }
}

/// A button on a notification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotificationAction {
    /// What the sender will be told was pressed. For a freedesktop notification this is the
    /// action key that goes back out in `ActionInvoked`. For one of ours it is the name of an
    /// action on the sending app's own control surface.
    pub id: String,
    /// What the button says.
    pub label: String,
    /// Arguments for that control-surface action.
    ///
    /// The freedesktop spec has `ActionInvoked` to tell a sender its button was pressed. Our own
    /// apps have no such signal — an app that posted a notification and then exited has nothing
    /// listening at all — so for a `yantrik` notification the shell presses the button *on the
    /// sender's behalf*, through the control surface the app already publishes, starting the app
    /// if it is not running. That needs the arguments, and this is where they ride: Download
    /// Manager's "Open folder" is `open_folder` with `{"id": 4}`, which is the same call a
    /// person makes by clicking the button in its window.
    ///
    /// Without this, a button on one of our notifications would be a control that does nothing,
    /// which this repo forbids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<serde_json::Value>,
}

impl NotificationAction {
    /// A button that takes no arguments.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            args: None,
        }
    }

    /// A button that calls the sending app's action with these arguments.
    pub fn with_args(mut self, args: serde_json::Value) -> Self {
        self.args = Some(args);
        self
    }
}

/// One notification, as stored and as handed to anyone who asks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notification {
    /// The store's own id, a decimal counter as a string: "1", "2", …
    ///
    /// A number rather than a uuid because the freedesktop spec's `Notify` has to answer with a
    /// `u32` the caller can later pass to `CloseNotification` or as `replaces_id`. With uuids
    /// the service had to keep a second id space and a map between them, and any gap between the
    /// two is a notification that cannot be closed by the program that sent it.
    pub id: String,
    /// Who is speaking, as the person would recognise them: "Downloads", "Chromium", "Calendar".
    pub app: String,
    pub title: String,
    pub body: String,
    pub urgency: Urgency,
    /// RFC 3339, UTC.
    pub created_at: String,
    pub read: bool,
    /// Dismissed notifications stay in the file for [`DISMISSED_TTL_SECS`] so that `since` can
    /// tell a client they went away, and so history survives closing a toast.
    pub dismissed: bool,
    pub actions: Vec<NotificationAction>,
    pub source: Source,
    /// The id this one replaced, when the sender asked to update rather than add.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces_id: Option<String>,
    /// Who this machine established sent it — beside `app`, which is only what was said.
    ///
    /// Optional on read so a store written before this existed still loads, and absent on a
    /// freedesktop notification, whose door has not asked the bus who was behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<Sender>,
    /// The picture the sender attached, as [`AddRequest::image`] describes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Set when a mind sent this as a notice ([`notice`]): its id, family, reason, button and what
    /// the OS decided. Absent on every other notification, and on every record written before
    /// notices existed, which load as they always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<notice::Notice>,
    /// The store revision at which this notification last changed. `since` compares against it.
    pub revision: u64,
}

/// Who sent a notification, as this machine established it — kept beside `app`, which is only
/// what the sender said.
///
/// Found on 22 September 2026 (#114): a mind posted `app: "Yantrik"` with a body that was false
/// in every particular, and the stored record had nothing in it but what that caller had
/// written. The approval card had already been through this (#43) and answers with two lines it
/// refuses to merge — the name the caller gave itself, and the program the kernel says opened
/// the socket. A notification now carries the same two, and the shell draws them in the same
/// words.
///
/// None of this is set by the request. The service fills it in from `SO_PEERCRED` at the
/// moment the call arrives, which is the only moment the peer is certainly still there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Sender {
    /// `app` exactly as the caller gave it. `None` when it gave none and `app` was filled in
    /// from the verified program — so a reader can tell "it called itself Downloads" from "it
    /// was download-manager".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed: Option<String>,
    /// The program that opened the socket, as the shell's approval card prints it: the first
    /// thing in its ancestry a person would recognise, with its pid — or `could not be
    /// identified`, never a blank and never a guess.
    pub verified: String,
    /// The pid that line is about. `0` when nothing was established.
    #[serde(default)]
    pub pid: i32,
    /// Its `/proc/<pid>/exe`, empty when unknown. The line shows the command line, which says
    /// more; this is the path a person checks afterwards.
    #[serde(default)]
    pub exe: String,
    /// The process on the socket itself — not the first recognisable one `verified` and `exe`
    /// are about — was the installed desktop: the shell or this service, judged by the service
    /// at the moment of the call. The only thing that earns a card the desktop's own plain
    /// "Source process confirmed: yantrik-ui".
    ///
    /// Not `exe`, because `exe` names the first recognisable ancestor: a mind calling through a
    /// bridge the shell spawned has `yos` on the socket and `yantrik-ui` above it, and its `exe`
    /// is the shell's (security re-review of #611). `false` on a record written before this
    /// existed, which is the direction to fail in.
    ///
    /// It does not hold against a process running as the person's own user, which can exec the
    /// real binary after connecting; see docs/notifications-provenance.md.
    #[serde(default)]
    pub desktop: bool,
}

/// What a sender posts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddRequest {
    pub app: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub urgency: Urgency,
    #[serde(default)]
    pub actions: Vec<NotificationAction>,
    #[serde(default)]
    pub source: Source,
    /// Replace this notification instead of adding another. Used by progress-style senders and
    /// by the freedesktop `replaces_id` argument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces_id: Option<String>,
    /// A picture of what the notification is about, as an absolute path: a screenshot's
    /// thumbnail. The shell draws it only on a notification the desktop itself sent, and only
    /// for a capture it saved, so a caller cannot make the shell load any file it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// A notice a harness sent, posted by the harness host on its behalf. Honoured only from a
    /// caller the store judges to be the desktop; from anything else it is stripped and the
    /// notification is stored plain, so `yos notify` from a mind's tool cannot forge another
    /// harness's notice or spend the budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<notice::NoticePost>,
}

/// The answer to [`SINCE`]: where the store is now, and everything that changed to get there.
///
/// `changed` includes notifications that were dismissed or marked read, not only new ones —
/// a client that only heard about additions would keep drawing a toast the person just closed
/// from the notification centre.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Since {
    pub revision: u64,
    pub changed: Vec<Notification>,
    /// The person's initiative settings as the store holds them, so the shell's mirror (and the
    /// harness host, which reads it) learns of a change within one poll. Absent from an older
    /// service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initiative: Option<notice::Initiative>,
    /// Which account and program each harness id belongs to, by id. Only for the desktop, which
    /// shows them in Settings so the person can forget one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_bindings: Option<std::collections::BTreeMap<String, notice::HarnessBinding>>,
    /// The ids that left the store since `revision` (removed, not dismissed: a card taken away, a record
    /// pruned). A mirror that was told only what changed would draw them for ever.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
    /// The store no longer remembers what went after the reader's revision (it keeps the last
    /// [`MAX_REMOVED`]; a restart forgets them): `changed` is then everything, and the mirror starts anew.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
}

/// How many removals the store remembers, with the revision they went at.
pub const MAX_REMOVED: usize = 500;

impl Since {
    /// A poll that says only where the store is.
    pub fn at(revision: u64) -> Since {
        Since { revision, changed: Vec::new(), initiative: None, harness_bindings: None, removed: Vec::new(), reset: false }
    }

    /// Apply to a mirror's `items` (oldest first) what `changed` replaces and `removed` takes away. The one
    /// place the desktop's mirror does it, so a test can hold the logic. Answers the ids that left the mirror
    /// because the poll named them (or because it was told to read everything anew and they were not in it).
    pub fn apply_to(&self, items: &mut Vec<Notification>) -> Vec<String> {
        let mut gone = Vec::new();
        if self.reset {
            let again: std::collections::HashSet<&str> = self.changed.iter().map(|n| n.id.as_str()).collect();
            gone.extend(items.iter().filter(|n| !again.contains(n.id.as_str())).map(|n| n.id.clone()));
            items.clear();
        }
        for incoming in &self.changed {
            match items.iter().position(|e| e.id == incoming.id) {
                Some(i) => items[i] = incoming.clone(),
                None => items.push(incoming.clone()),
            }
        }
        items.retain(|n| {
            let drop = self.removed.contains(&n.id);
            if drop {
                gone.push(n.id.clone());
            }
            !drop
        });
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urgency_words_round_trip() {
        for u in [Urgency::Low, Urgency::Normal, Urgency::Critical] {
            assert_eq!(Urgency::parse(u.as_str()), u);
            assert_eq!(Urgency::from_hint_byte(u.hint_byte()), u);
        }
    }

    #[test]
    fn unknown_urgency_is_normal_not_an_error() {
        // A notification with a typo in one field still has to be delivered.
        assert_eq!(Urgency::parse("high"), Urgency::Normal);
        assert_eq!(Urgency::parse(""), Urgency::Normal);
        assert_eq!(Urgency::from_hint_byte(200), Urgency::Normal);
    }

    #[test]
    fn urgency_is_lowercase_on_the_wire() {
        assert_eq!(
            serde_json::to_string(&Urgency::Critical).unwrap(),
            "\"critical\""
        );
        assert_eq!(
            serde_json::from_str::<Urgency>("\"low\"").unwrap(),
            Urgency::Low
        );
    }

    #[test]
    fn a_record_written_before_the_sender_existed_still_loads() {
        // `~/.local/share/yantrik/notifications.json` on every machine that took the update
        // holds records with exactly these fields and nothing about who sent them. A field that
        // failed to parse would empty the whole store at the next start.
        let old = r#"{"id":"134","app":"Yantrik","title":"Studio finished","body":"","urgency":"normal","created_at":"2026-09-23T00:43:53Z","read":true,"dismissed":true,"actions":[],"source":"yantrik","revision":237}"#;
        let n: Notification = serde_json::from_str(old).expect("an old record parses");
        assert_eq!(n.sender, None);
        // And it is written back without inventing one.
        assert!(!serde_json::to_string(&n).unwrap().contains("sender"));

        let mut n = n;
        n.sender = Some(Sender {
            claimed: Some("Yantrik".into()),
            verified: "python -m hermes_cli.main gateway run (pid 689)".into(),
            pid: 689,
            exe: "/home/yantrik/.hermes/hermes-agent/venv/bin/python".into(),
            desktop: false,
        });
        let text = serde_json::to_string(&n).unwrap();
        let back: Notification = serde_json::from_str(&text).unwrap();
        assert_eq!(back.sender, n.sender);

        // A sender record written before `desktop` existed reads as not the desktop.
        let old_sender = r#"{"claimed":"Yantrik","verified":"yantrik-ui config.yaml (pid 7)","pid":7,"exe":"/opt/yantrik/bin/yantrik-ui"}"#;
        let s: Sender = serde_json::from_str(old_sender).expect("an old sender parses");
        assert!(!s.desktop);
    }

    #[test]
    fn a_record_written_before_notices_existed_loads_unchanged() {
        // The same record as above: every machine's store holds hundreds of these. One that
        // failed to parse for want of `notice` would empty the store at the next start.
        let old = r#"{"id":"134","app":"Yantrik","title":"Studio finished","body":"","urgency":"normal","created_at":"2026-09-23T00:43:53Z","read":true,"dismissed":true,"actions":[],"source":"yantrik","revision":237}"#;
        let n: Notification = serde_json::from_str(old).expect("an old record parses");
        assert_eq!(n.notice, None);
        assert_eq!(serde_json::to_string(&n).unwrap(), old, "and is written back byte for byte");
        // An older service's `since` answer has no settings in it.
        let since: Since = serde_json::from_str(r#"{"revision":3,"changed":[]}"#).unwrap();
        assert_eq!(since.initiative, None);
        // And an older sender's request has no notice in it.
        let req: AddRequest = serde_json::from_str(r#"{"app":"x","title":"y"}"#).unwrap();
        assert!(req.notice.is_none());
    }

    #[test]
    fn a_notice_record_round_trips() {
        use notice::*;
        let record = Notice {
            notice_id: "rem-1".into(),
            family: Family::Reminder,
            why: "You asked for this reminder.".into(),
            evidence: vec!["task:41".into()],
            attention: Attention::Interrupt,
            useful_until: Some("2026-10-16T19:30:00Z".into()),
            subject: None,
            supersedes: None,
            action: Some(NoticeAction { label: "Open note".into(), kind: ActionKind::OpenNote, reference: "n-7f3a".into() }),
            ask: None,
            more: vec![],
            question: None,
            harness: NoticeHarness { id: "mind".into(), uid: Some(998), verified: "yantrik-mind (pid 77)".into(), name: "Yantrik Mind".into(), program: "yantrik-mind".into() },
            granted: Attention::Interrupt,
            grant_reason: GrantReason::Granted,
            held_until: None,
            shown_as: Some("toast".into()),
            shown_at: Some("2026-10-16T19:03:11Z".into()),
            opened_at: None,
            clamped: vec!["body".into()],
            feedback: vec![Feedback { seq: 12, notice_id: "rem-1".into(), kind: FeedbackKind::NotNow, seen_at: Some("2026-10-16T19:03:11Z".into()), opened_at: None, at: "2026-10-16T19:03:20Z".into() }],
        };
        let text = serde_json::to_string(&record).unwrap();
        assert!(text.contains(r#""ref":"n-7f3a""#), "{text}");
        assert!(text.contains(r#""kind":"not_now""#), "{text}");
        let back: Notice = serde_json::from_str(&text).unwrap();
        assert_eq!(back, record);
    }

    #[test]
    fn clamp_counts_characters_not_bytes() {
        // Four characters, twelve bytes. Cutting at a byte offset here would write invalid
        // UTF-8 into the store and the next start would fail to parse the whole file.
        let devanagari = "नमस्ते";
        let cut = clamp(devanagari, 3);
        assert_eq!(cut.chars().count(), 3);
        assert!(devanagari.starts_with(&cut));
        assert_eq!(clamp("short", 100), "short");
    }
}
