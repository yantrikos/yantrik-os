//! "Prepared for …": the card the desktop leaves when a "Prepare for me" job has finished (or
//! been stopped or capped), one per item (#1416, slice 5, round 2).
//!
//! The shell's job writes the line ("Prepared for 'Record the 60 s demo video': shot list,
//! script, 5 sources"), the folder, and whether it made `summary.md`. This makes the card and
//! the store grants its attention through the same path as every other card (`add_os_notice_at`,
//! family `discovery`): quiet hours, the person's On / Inbox only / Off for the family and the
//! day's two interrupts all apply. The buttons are the card's: **Open summary**
//! (`summary.md` in the folder), **Open folder** and **Discard**, and "Why you got this". The service stores and shows words;
//! the shell carries out the presses, and checks the folder's shape when it does (directly inside
//! `Documents/Prepared`, not hidden, not a link; the UI thread has no database to look it up in
//! the ledger). `more` is accepted only on this OS path: the store drops it from a mind's notice.
//!
//! Nothing is posted when "Prepare for me" is off.

use chrono::{DateTime, Local, Utc};
use yantrik_ipc_contracts::notifications::opt_in::prepare_for_me_on;

use crate::store::Store;

const NAME: &str = "Yantrik";
const MAX_ITEM_ID: usize = 64;

/// What the shell says it made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub item_id: String,
    /// The card's title, in plain words ("Ready for your irrigation review").
    pub line: String,
    /// The card's sentence ("6 sources gathered. The summary isn't written yet."); may be empty.
    pub body: String,
    /// `~/Documents/Prepared/<day>-<name>`, absolute.
    pub folder: String,
    /// Whether `summary.md` was made in the folder.
    pub summary: bool,
    pub why: String,
    /// What did not happen, in plain words ("no web sources: …"); empty when all did.
    pub missing: String,
    /// When the event starts, in Unix seconds: the card is useful until then.
    pub starts_at: Option<i64>,
    /// The event's own title, as the calendar has it; the line says this.
    pub subject: Option<String>,
}

impl Done {
    pub fn parse(params: &serde_json::Value) -> Result<Done, String> {
        let text = |k: &str| params[k].as_str().unwrap_or_default().trim().to_string();
        let item_id = text("item_id");
        if item_id.is_empty() || item_id.len() > MAX_ITEM_ID || !item_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("`item_id` is not an id the calendar issues".into());
        }
        let (line, folder, why) = (text("line"), text("folder"), text("why"));
        if line.is_empty() || why.is_empty() {
            return Err("`line` and `why` are needed".into());
        }
        if !folder.starts_with('/') || folder.contains("..") || !folder.contains("/Prepared/") {
            return Err("`folder` is a folder under Prepared".into());
        }
        let body: String = text("body").chars().filter(|c| !c.is_control()).take(300).collect();
        let missing: String = text("missing").chars().filter(|c| !c.is_control()).take(300).collect();
        let starts_at = params["starts_at"].as_i64().filter(|t| *t > 0);
        let subject = Some(text("subject")).filter(|s| !s.is_empty());
        Ok(Done { item_id, line, body, folder, summary: params["summary"].as_bool().unwrap_or(false), why, missing, starts_at, subject })
    }
}

/// The card's id: one per item, so a repeat is the same card.
pub fn notice_id(item: &str) -> String {
    format!("prepared:{item}")
}

pub fn announce(store: &Store, done: &Done, now: DateTime<Local>) -> serde_json::Value {
    if !prepare_for_me_on(&store.initiative()) {
        return serde_json::json!({ "stored": false, "refused": "Prepare for me is off" });
    }
    let mut notice = serde_json::json!({
        "notice_id": notice_id(&done.item_id),
        "family": "discovery",
        "title": done.line,
        "body": done.body,
        "why": done.why,
        "attention": "interrupt",
        // The earlier "prepare for what's next" card for this item is answered by this one.
        "supersedes": format!("prep:{}", done.item_id),
        "more": [
            { "kind": "open_folder", "ref": done.folder, "label": "Show me" },
            { "kind": "discard_prepared", "ref": done.folder, "label": "Discard" },
        ],
    });
    // Past the event's start the card is no use: it leaves the line then, and the line says the time.
    if let Some(start) = done.starts_at.and_then(|t| DateTime::<Utc>::from_timestamp(t, 0)) {
        notice["useful_until"] = start.to_rfc3339().into();
    }
    if let Some(subject) = &done.subject {
        notice["subject"] = subject.as_str().into();
    }
    if done.summary {
        notice["action"] = serde_json::json!({ "kind": "open_summary", "ref": format!("{}/summary.md", done.folder.trim_end_matches('/')), "label": "Open summary" });
    }
    store.add_os_notice_at(NAME, notice, now.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ipc_contracts::notifications::notice::ActionKind;
    use yantrik_ipc_contracts::notifications::opt_in::set_prepare_for_me;

    fn test_store() -> Store {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!("prepared-notice-{}-{}.json", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_file(&path);
        Store::open(path)
    }

    fn done() -> Done {
        Done {
            item_id: "e1".into(),
            line: "Ready for your demo video".into(),
            body: "5 sources gathered.".into(),
            folder: "/home/p/Documents/Prepared/2026-11-26-record-the-60-s-demo-video".into(),
            summary: true,
            why: "You turned on Prepare for me, and this is due soon.".into(),
            missing: String::new(),
            starts_at: Some(1_800_000_000),
            subject: Some("Record the demo video".into()),
        }
    }

    #[test]
    fn the_request_is_read_and_a_bad_folder_is_refused() {
        let p = serde_json::json!({ "item_id": "e1", "line": "L", "folder": "/home/p/Documents/Prepared/x", "why": "w" });
        assert!(Done::parse(&p).is_ok());
        for folder in ["/home/p/Documents/mine", "Prepared/x", "/home/p/Documents/Prepared/../x", ""] {
            let mut bad = p.clone();
            bad["folder"] = folder.into();
            assert!(Done::parse(&bad).is_err(), "{folder}");
        }
        let mut bad = p.clone();
        bad["item_id"] = "../x".into();
        assert!(Done::parse(&bad).is_err());
    }

    #[test]
    fn off_by_default_so_nothing_is_stored() {
        let store = test_store();
        assert_eq!(announce(&store, &done(), Local::now())["stored"], false);
        assert!(store.list().is_empty());
    }

    #[test]
    fn the_card_says_what_is_ready_and_has_show_me_and_discard_once_per_item() {
        let store = test_store();
        store.set_initiative(|s| { set_prepare_for_me(s, true); Ok(()) }).unwrap();
        let now = Local::now();
        let answer = announce(&store, &done(), now);
        assert_eq!(answer["stored"], true, "{answer}");
        let (title, body, notice) = store.list().into_iter().find_map(|n| n.notice.map(|c| (n.title, n.body, c))).expect("a card");
        assert_eq!(title, done().line);
        assert!(!notice.why.is_empty(), "Why you got this");
        let open = notice.action.as_ref().expect("Open summary, since summary.md exists");
        assert_eq!((open.kind.clone(), open.reference.as_str()), (ActionKind::OpenSummary, "/home/p/Documents/Prepared/2026-11-26-record-the-60-s-demo-video/summary.md"));
        assert_eq!(notice.useful_until.as_deref(), Some("2027-01-15T08:00:00+00:00"), "useful until the event starts");
        let more: Vec<(ActionKind, &str)> = notice.more.iter().map(|a| (a.kind.clone(), a.label.as_str())).collect();
        assert_eq!(more, [(ActionKind::OpenFolder, "Show me"), (ActionKind::DiscardPrepared, "Discard")]);
        assert!(notice.more.iter().all(|a| a.reference == done().folder));
        assert_eq!(title, "Ready for your demo video");
        assert_eq!(notice.subject.as_deref(), Some("Record the demo video"), "the line says the event's title, not the card's");
        let shown = format!("{title} {}", body);
        assert!(!shown.contains('/') && !shown.contains("Not done"), "no path, no log words: {shown}");
        assert!(!format!("{notice:?}").to_lowercase().contains("note"), "the card never mentions a note");
        assert_eq!(announce(&store, &done(), now)["duplicate"], true, "once per item");
    }

    /// From a finished job's own request to the stored card: the agenda's `calendar:<id>` key, the
    /// shell's params and the service's parse (the round 5 card never showed because that key has
    /// a colon).
    #[test]
    fn a_finished_jobs_request_is_accepted_and_the_card_replaces_the_earlier_one() {
        use yantrik_ipc_contracts::notifications::prepared::done_params;
        let store = test_store();
        store.set_initiative(|s| { set_prepare_for_me(s, true); Ok(()) }).unwrap();
        let params = done_params(
            "calendar:4f1c-22ab",
            "Ready for your demo video",
            "3 sources gathered.",
            "/home/p/Documents/Prepared/2026-11-27-record-the-60-s-demo-video",
            false,
            "You turned on Prepare for me.",
            &["no web sources: the search was not allowed".to_string()],
            None,
            "",
        );
        let d = Done::parse(&params).expect("the service takes what the shell sends");
        assert_eq!(d.item_id, "4f1c-22ab");
        let answer = announce(&store, &d, Local::now());
        assert_eq!(answer["stored"], true, "{answer}");
        let n = store.list().into_iter().find_map(|n| n.notice.map(|c| (n.title, c))).expect("a card");
        assert!(n.0.starts_with("Ready for"));
        assert!(n.1.action.is_none(), "no summary.md, no Open summary");
        assert!(n.1.useful_until.is_none(), "no start sent, none claimed");
        assert!(n.1.more.iter().any(|a| a.label == "Show me"));
    }
}
