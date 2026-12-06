//! One record of each thing Y did, and the one press that takes it back (#1545, Hold Y S3).
//!
//! A receipt is written once, by [`write`], at the three places where the shell learns of a done
//! thing: an unasked action logged (`mind_mode::record_checked`), a grant spent
//! (`approvals::consume`) and a prepare job ended (`prepare_work`). It holds the time, the helper as
//! it claimed to be and as the machine verified it, the app and action, the object (kind, id, label),
//! the card's id when one was pressed, the take-back or "cannot", and its state.
//!
//! **Kept as the audit is kept**: its own folder (`<data>/receipts/`, `0700`), the file `0600`, set
//! at every write, never through a link, never in the person's shared data folder
//! (`audit_store`'s `private_dir` and `private_file`). Append-only: a later fact (the object an app
//! reported, the time it was taken back) is a line of its own; reading folds the lines. When the file
//! passes [`FILE_MAX`] it is renamed, whole, to `receipts-<unix>.jsonl` beside it, never deleted; a
//! receipt in a renamed file can no longer be taken back.
//!
//! **What a helper cannot do here.** A receipt's take-back is never taken from a caller's word. It is
//! derived by [`take_back_for`] from a table in this file (app, action, object kind) and compared
//! with what the receipt holds when it is pressed, so a receipt is only ever pressed for the app that
//! made it, with the one action that table names for what that action made, with the object's id as
//! its only argument. The action each app answers to is `shell_only`: `app.act` refuses it to every
//! caller, and only [`crate::wire::app_act::press_blocking`] sends it. The object an app reports
//! (`object_reported`) is the reporter's claim, accepted once per receipt, only for an action in the
//! table and only as a bounded id: the app still refuses what a helper did not make (Calendar) and
//! Notes moves only to the Trash.

use crate::audit_store::{private_dir, private_file};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How large the live file may get before it is renamed whole.
pub const FILE_MAX: u64 = 4 * 1024 * 1024;
/// The most characters of an object's id or label.
const FIELD_MAX: usize = 200;
/// The most recipients one receipt keeps.
const RECIPIENTS_MAX: usize = 20;

/// One writer at a time: the file, its rotation and the folds are done together.
static WRITING: Mutex<()> = Mutex::new(());
/// Receipts being taken back right now, so a second press of the same one is refused, not run.
static PRESSING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What a receipt is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Done,
    /// It left this machine and cannot be called back.
    Sent,
    TakenBack,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Done => "done",
            State::Sent => "sent",
            State::TakenBack => "taken_back",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub kind: String,
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeBack {
    pub app: String,
    pub action: String,
    pub args: Value,
}

#[derive(Clone, Debug)]
pub struct Receipt {
    pub id: String,
    pub unix: u64,
    pub at: String,
    /// "unasked", "grant" or "prepared": which of the three places wrote it.
    pub source: String,
    pub claimed: String,
    pub verified: String,
    pub app: String,
    pub action: String,
    pub object: Option<Object>,
    pub card: Option<String>,
    pub take_back: Option<TakeBack>,
    pub state: State,
    pub taken_back_unix: Option<u64>,
    pub args_sha: Option<String>,
    pub recipients: Vec<String>,
}

impl Receipt {
    /// What `describe shell` and the hand show for it. The id is what `take_back` takes.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "unix": self.unix, "at": self.at, "source": self.source,
            "helper": { "claimed": self.claimed, "verified": self.verified },
            "app": self.app, "action": self.action,
            "object": self.object.as_ref().map(|o| json!({ "kind": o.kind, "id": o.id, "label": o.label })),
            "card": self.card,
            "take_back": self.take_back.as_ref().map(|t| json!({ "app": t.app, "action": t.action, "args": t.args })).unwrap_or(json!("cannot")),
            "state": self.state.as_str(), "taken_back_unix": self.taken_back_unix,
        })
    }
}

/// What the shell knows when it writes one.
pub struct Draft<'a> {
    pub source: &'a str,
    pub claimed: &'a str,
    pub verified: &'a str,
    pub app: &'a str,
    pub action: &'a str,
    pub card: Option<&'a str>,
    pub args_sha: Option<&'a str>,
    pub sent: bool,
    pub object: Option<Object>,
    pub recipients: Vec<String>,
}

/// The action an app answers a take-back with, and the word its confirming reply carries, for what
/// `app`'s `action` made. The only place a take-back is named: adding an app is adding a row.
fn take_back_for(app: &str, action: &str, object: &Object) -> Option<(TakeBack, &'static str)> {
    let (act, confirms) = match (app, action, object.kind.as_str()) {
        ("calendar", "add_event", "event") => ("take_back_event", "deleted"),
        ("notes", "new_note", "note") => ("take_back_note", "trashed"),
        _ => return None,
    };
    Some((TakeBack { app: app.into(), action: act.into(), args: json!({ "id": object.id }) }, confirms))
}

/// An object id or label as kept: bounded, one line, no control characters; `None` when empty.
fn clean(text: &str) -> Option<String> {
    let t: String = text.chars().filter(|c| !c.is_control()).take(FIELD_MAX).collect();
    (!t.trim().is_empty()).then_some(t)
}

/// The object an app's answer names (`{"object": {kind, id, label}}`), bounded.
pub fn object_of(answer: &Value) -> Option<Object> {
    let o = answer.get("object")?;
    Some(Object { kind: clean(o["kind"].as_str()?)?, id: clean(o["id"].as_str()?)?, label: clean(o["label"].as_str().unwrap_or_default()).unwrap_or_default() })
}

fn random_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    match std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
        Ok(()) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
        // Without a source of randomness there is no unguessable id: no receipt is better than one a
        // helper could name.
        Err(_) => String::new(),
    }
}

/// A line of `fold`'s input to the `Receipt` it makes, or `None` for any other kind of line.
fn receipt_of(v: &Value) -> Option<Receipt> {
    let text = |k: &str| v[k].as_str().map(str::to_string);
    let object = Some(&v["object"]).filter(|o| o.is_object()).and_then(|o| Some(Object { kind: o["kind"].as_str()?.into(), id: o["id"].as_str()?.into(), label: o["label"].as_str()?.into() }));
    let take_back = Some(&v["take_back"]).filter(|t| t.is_object()).and_then(|t| Some(TakeBack { app: t["app"].as_str()?.into(), action: t["action"].as_str()?.into(), args: t["args"].clone() }));
    Some(Receipt {
        id: text("id").filter(|i| !i.is_empty())?,
        unix: v["unix"].as_u64()?,
        at: text("at")?,
        source: text("source")?,
        claimed: text("claimed")?,
        verified: text("verified")?,
        app: text("app")?,
        action: text("action")?,
        object,
        card: text("card"),
        take_back,
        state: if v["state"] == "sent" { State::Sent } else { State::Done },
        taken_back_unix: None,
        args_sha: text("args_sha"),
        recipients: v["recipients"].as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect()).unwrap_or_default(),
    })
}

/// The receipts in `path`, oldest first, with the lines that came later folded in.
fn fold(path: &Path) -> Vec<Receipt> {
    let Ok(body) = std::fs::read_to_string(path) else { return Vec::new() };
    let mut all: Vec<Receipt> = Vec::new();
    for v in body.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        match v["kind"].as_str() {
            Some("receipt") => all.extend(receipt_of(&v)),
            Some("object") => {
                let (Some(id), Some(o)) = (v["id"].as_str(), object_of(&v)) else { continue };
                if let Some(r) = all.iter_mut().find(|r| r.id == id && r.object.is_none() && r.state == State::Done) {
                    r.take_back = take_back_for(&r.app, &r.action, &o).map(|t| t.0);
                    r.object = Some(o);
                }
            }
            Some("taken_back") => {
                if let (Some(id), Some(at)) = (v["id"].as_str(), v["unix"].as_u64()) {
                    all.iter_mut().filter(|r| r.id == id && r.state == State::Done).for_each(|r| (r.state, r.taken_back_unix) = (State::TakenBack, Some(at)));
                }
            }
            _ => {}
        }
    }
    all
}

fn append(path: &Path, line: &Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        private_dir(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > FILE_MAX) {
        std::fs::rename(path, path.with_file_name(format!("receipts-{}.jsonl", crate::mind_mode::unix_now())))?;
    }
    let mut file = private_file(path, true)?;
    writeln!(file, "{line}")?;
    file.sync_all()
}

/// The file on an installed shell; a folder of the run's own under test.
fn path() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("yantrik-receipts-under-test-{}/receipts.jsonl", std::process::id()));
    #[cfg(not(test))]
    PathBuf::from(format!("{}/.local/share/yantrik/receipts/receipts.jsonl", std::env::var("HOME").unwrap_or_else(|_| "/root".into())))
}

/// Write one receipt to `path`; its id, or `None` when it could not be kept (the thing done stands).
fn write_at(path: &Path, d: Draft<'_>) -> Option<String> {
    let id = Some(random_id()).filter(|i| !i.is_empty())?;
    let object = d.object.filter(|_| !d.sent);
    let take_back = object.as_ref().and_then(|o| take_back_for(d.app, d.action, o)).map(|t| t.0);
    let recipients: Vec<&String> = d.recipients.iter().take(RECIPIENTS_MAX).collect();
    let line = json!({
        "kind": "receipt", "id": id, "unix": crate::mind_mode::unix_now(), "at": crate::app_context::current_time_hhmm(),
        "source": d.source, "claimed": d.claimed, "verified": d.verified, "app": d.app, "action": d.action,
        "object": object.as_ref().map(|o| json!({ "kind": o.kind, "id": o.id, "label": o.label })),
        "card": d.card, "args_sha": d.args_sha, "recipients": recipients,
        "take_back": take_back.as_ref().map(|t| json!({ "app": t.app, "action": t.action, "args": t.args })),
        "state": if d.sent { "sent" } else { "done" },
    });
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    match append(path, &line) {
        Ok(()) => Some(id),
        Err(e) => {
            tracing::warn!(error = %e, "could not write a receipt");
            None
        }
    }
}

/// The one function every place calls.
pub fn write(d: Draft<'_>) -> Option<String> {
    write_at(&path(), d)
}

/// An unasked action was logged (beside `AuditEntry`): its receipt, with no object until the
/// caller's report brings one.
pub fn unasked(entry: &crate::mind_mode::AuditEntry) {
    write(Draft { source: "unasked", claimed: &entry.requester, verified: &entry.verified.line, app: &entry.app, action: &entry.action, card: None, args_sha: Some(&entry.args_sha), sent: false, object: None, recipients: Vec::new() });
}

/// A grant was spent (beside `approvals::record_line`). `send_mail` is a send; everything else done.
pub fn grant_spent(id: &str, app: &str, action: &str, args: &Value) {
    let card = crate::approvals::card(id);
    let (claimed, verified) = card.as_ref().map(|c| (c.requester.as_str(), c.verified.line.as_str())).unwrap_or(("", ""));
    let sent = (app, action) == ("shell", "send_mail");
    let recipients = if sent { recipients_of(args) } else { Vec::new() };
    write(Draft { source: "grant", claimed, verified, app, action, card: Some(id), args_sha: None, sent, object: None, recipients });
}

/// A prepare job ended having written something (`prepare_work`): one receipt per folder, no
/// take-back (the folder's own Discard is the card's button).
pub fn prepared(title: &str, folder: &str) {
    let label = clean(title).unwrap_or_default();
    write(Draft { source: "prepared", claimed: "prepare for me", verified: "the shell's own job", app: "prepare", action: "prepare_for_me", card: None, args_sha: None, sent: false, object: Some(Object { kind: "folder".into(), id: clean(folder).unwrap_or_default(), label }), recipients: Vec::new() });
}

/// The first names of whom a `send_mail` was for: `to`, `cc` and `bcc`, each a text or the JSON text
/// of one (the card's quoting).
fn recipients_of(args: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["to", "cc", "bcc"] {
        let raw = args[key].as_str().unwrap_or_default();
        let text = serde_json::from_str::<String>(raw).unwrap_or_else(|_| raw.to_string());
        out.extend(text.split([',', ';']).map(crate::left_today::first_name).filter(|n| !n.is_empty()));
    }
    out
}

/// A caller reported the answer an app gave to an unasked action (`record_unasked_action`'s
/// `result_json`). The object it names is kept once, on the newest receipt for that app, action and
/// full-argument hash that has none, and only when the table has a take-back for it.
pub fn object_reported(app: &str, action: &str, args_sha: &str, answer: &Value) {
    object_reported_at(&path(), app, action, args_sha, answer);
}

fn object_reported_at(file: &Path, app: &str, action: &str, args_sha: &str, answer: &Value) {
    let Some(object) = object_of(answer) else { return };
    if take_back_for(app, action, &object).is_none() {
        return;
    }
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(id) = fold(file).into_iter().rev().find(|r| r.source == "unasked" && r.app == app && r.action == action && r.args_sha.as_deref() == Some(args_sha) && r.object.is_none() && r.state == State::Done).map(|r| r.id) else { return };
    let line = json!({ "kind": "object", "id": id, "object": { "kind": object.kind, "id": object.id, "label": object.label } });
    if let Err(e) = append(file, &line) {
        tracing::warn!(error = %e, "could not add an object to a receipt");
    }
}

/// Today's receipts, oldest first, from `since` (unix seconds).
pub fn since(since: u64) -> Vec<Receipt> {
    fold(&path()).into_iter().filter(|r| r.unix >= since).collect()
}

/// Press the take-back recorded for receipt `id`. `press` sends the app its action (it is
/// `wire::app_act::press_blocking`). Refused, with nothing pressed, when the id is not a receipt of
/// ours, when it is not `done`, when it has no take-back, when the take-back is not the one the table
/// names for that app, action and object, or when the same receipt is being pressed now. Marked only
/// on the app's confirming reply; any other reply leaves the receipt as it was.
pub fn take_back(id: &str, press: &dyn Fn(&TakeBack) -> Result<Value, String>) -> Result<String, String> {
    take_back_at(&path(), id, press)
}

fn take_back_at(file: &Path, id: &str, press: &dyn Fn(&TakeBack) -> Result<Value, String>) -> Result<String, String> {
    let (receipt, tb, confirms) = {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let receipt = fold(file).into_iter().find(|r| !id.is_empty() && r.id == id).ok_or("There is no receipt with that id.")?;
        match receipt.state {
            State::TakenBack => return Err("That has been taken back already.".into()),
            State::Sent => return Err("That has left this machine and cannot be taken back.".into()),
            State::Done => {}
        }
        let held = receipt.take_back.clone().ok_or("That cannot be taken back.")?;
        let (named, confirms) = receipt.object.as_ref().and_then(|o| take_back_for(&receipt.app, &receipt.action, o)).ok_or("That cannot be taken back.")?;
        if held != named {
            return Err("That receipt's take-back is not the one its app may press, so nothing was pressed.".into());
        }
        let mut pressing = PRESSING.lock().unwrap_or_else(|e| e.into_inner());
        if pressing.iter().any(|p| p == id) {
            return Err("That is being taken back now.".into());
        }
        pressing.push(id.to_string());
        (receipt, named, confirms)
    };
    let reply = press(&tb);
    let result = match reply {
        Ok(v) if !v[confirms].is_null() => {
            let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
            let line = json!({ "kind": "taken_back", "id": receipt.id, "unix": crate::mind_mode::unix_now() });
            append(file, &line).map(|()| format!("Taken back: {}.", receipt.object.as_ref().map(|o| o.label.as_str()).unwrap_or("it"))).map_err(|e| format!("It was taken back, but the receipt could not be marked ({e})."))
        }
        Ok(_) => Err(format!("{} did not confirm it, so the receipt stays as it was.", tb.app)),
        Err(why) => Err(why),
    };
    PRESSING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != id);
    result
}

#[cfg(test)]
#[path = "receipts_tests.rs"]
mod tests;
