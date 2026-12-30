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
//! passes [`FILE_MAX`] it is renamed, whole, to `receipts-<unix>.jsonl` beside it (`-<n>` when that name is
//! taken), never deleted. A renamed file is gzipped only once it is from before today, so every receipt of
//! the day can still be taken back and counted; one from an earlier day can no longer be taken back.
//!
//! **What a helper cannot do here.** A receipt's take-back is never taken from a caller's word. It is
//! derived by [`take_back_for`] from a table in this file (app, action, object kind) and the key the app
//! made for the object, so a receipt is only ever pressed for the app that made it, with the one action
//! that table names for what that action made, with the object's id and that key as its only arguments.
//! The action each app answers to is `shell_only`: `app.act` refuses it to every caller, and only
//! [`crate::wire::app_act::press_blocking`] sends it.
//!
//! **Where the object comes from.** From the app that made it, never from a helper's report. After an
//! `app.act` by a caller that was not the person settles with a `take_back` in its answer, the app's
//! framework tells the shell (`record_made`), and the shell accepts that only from the installed program
//! of an app with a row in [`MADE_BY`], naming the app by that program and not by anything the call says.
//! The label is the app's own, bounded and cleaned here. A program imitating the app (the same-account
//! limit) can add a misleading row, but a take-back is only ever the table's action with the app's own key,
//! and the app refuses a key it did not make.

use yantrik_ipc_transport::make_list;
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
/// Renamed files kept as plain text; older ones are gzipped beside it (`receipts-<unix>.jsonl.gz`), not deleted.
const PLAIN_KEPT: usize = 8;

/// One writer at a time: the file, its rotation and the folds are done together.
static WRITING: Mutex<()> = Mutex::new(());
/// Receipts being taken back right now, so a second press of the same one is refused, not run.
static PRESSING: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// What `since` last read, and the files' size and time it was read at: `describe shell` is read often.
type Seen = (PathBuf, u64, u64, Option<std::time::SystemTime>, usize);
static INDEX: Mutex<Option<(Seen, Vec<Receipt>)>> = Mutex::new(None);

/// What a receipt is for.
mod made;
mod web;
pub use web::{turn_key, web_since, web_written, Search, Web};
pub use made::{app_of, left, made, made_own, program_of, Said, MADE_BY, UNIDENTIFIED};
#[cfg(test)]
use made::{left_at, made_at, made_own_at};
use made::copy_of;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Done,
    /// It left this machine and cannot be called back.
    Sent,
    TakenBack,
    /// The app says the object is no longer there (it was removed some other way): nothing is left to take back.
    Gone,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Done => "done",
            State::Sent => "sent",
            State::TakenBack => "taken_back",
            State::Gone => "gone",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub kind: String,
    pub id: String,
    pub label: String,
}

/// The one press a receipt may make. Only this file builds one (the fields are private), so the one
/// function that sends a press (`wire::app_act::press_blocking`) cannot be given anything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeBack {
    app: String,
    action: String,
    args: Value,
}

impl TakeBack {
    #[cfg(test)]
    pub fn for_test(app: &str, action: &str, args: Value) -> Self {
        Self { app: app.into(), action: action.into(), args }
    }
    /// The press that takes back the one line the direct lane added to a list (#1931): Notes' own
    /// `take_back_line`, with the note's file name, the key Notes made for exactly that line and exactly the
    /// text it added. Nothing else is built here from words the lane was given: a key that is not hex, a file
    /// name that is a path, or no text is no press.
    pub fn for_a_line(args: &Value) -> Option<Self> {
        let text = |k: &str| args.get(k).and_then(Value::as_str);
        let (id, key, added) = (text("id")?, text("key")?, text("added")?);
        let key_ok = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
        let id_ok = !id.is_empty() && id.len() <= 200 && !id.contains(['/', '\\']) && !id.starts_with('.');
        let added_ok = !added.is_empty() && added.len() <= 4000;
        (key_ok && id_ok && added_ok).then(|| Self { app: "notes".into(), action: "take_back_line".into(), args: json!({ "id": id, "key": key, "added": added }) })
    }
    /// The press that takes back the one note the direct lane made (#1989): Notes' own `take_back_note`, with the note's file
    /// name and the key Notes made for exactly that note. As [`TakeBack::for_a_line`]: a key that is not hex, a file name that is a
    /// path, or nothing is no press, and nothing but those two arguments is carried.
    pub fn for_a_note(args: &Value) -> Option<Self> {
        let text = |k: &str| args.get(k).and_then(Value::as_str);
        let (id, key) = (text("id")?, text("key")?);
        let key_ok = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
        let id_ok = !id.is_empty() && id.len() <= 200 && !id.contains(['/', '\\']) && !id.starts_with('.');
        (key_ok && id_ok).then(|| Self { app: "notes".into(), action: "take_back_note".into(), args: json!({ "id": id, "key": key }) })
    }
    pub fn app(&self) -> &str {
        &self.app
    }
    pub fn action(&self) -> &str {
        &self.action
    }
    pub fn args(&self) -> &Value {
        &self.args
    }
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
    /// The agent the shell verified made the call (`pi:c-7f3a91`: from the agent token and the kernel's
    /// ancestry, `approvals::Verified.agent`), written by the shell and never from a caller's words. Empty
    /// when none was established; then no conversation shows the receipt as an agent's.
    pub agent: String,
    /// The OS sorted the caller as the built-in companion (the shell's own process, for a call it noted, or the
    /// companion's own push). Written only there, as a typed fact; never read from the words of `verified`.
    pub companion: bool,
    pub app: String,
    pub action: String,
    pub object: Option<Object>,
    pub card: Option<String>,
    pub take_back: Option<TakeBack>,
    /// The key the app made for the take-back; never published, only pressed.
    key: Option<String>,
    pub state: State,
    pub taken_back_unix: Option<u64>,
    pub args_sha: Option<String>,
    pub recipients: Vec<String>,
}

impl Receipt {
    /// A receipt of `id` in `state`, with no maker and no object: for tests of what reads receipts.
    #[cfg(test)]
    pub fn for_test(id: &str, app: &str, action: &str, state: State) -> Self {
        Receipt { id: id.into(), unix: 100, at: "09:00".into(), source: "unasked".into(), claimed: String::new(), verified: String::new(), agent: String::new(), companion: false, app: app.into(), action: action.into(), object: None, card: None, take_back: None, key: None, state, taken_back_unix: (state == State::TakenBack).then_some(200), args_sha: None, recipients: Vec::new() }
    }

    /// What `describe shell` and the hand show for it. The id is what `take_back` takes.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id, "unix": self.unix, "at": self.at, "source": self.source,
            "helper": { "claimed": self.claimed, "verified": self.verified },
            "app": self.app, "action": self.action,
            "object": self.object.as_ref().map(|o| json!({ "kind": o.kind, "id": o.id, "label": o.label })),
            "card": self.card,
            "take_back": self.take_back.as_ref().map(|t| json!({ "app": t.app, "action": t.action, "args": { "id": t.args["id"] } })).unwrap_or(json!(if make_list::is_make(&self.app, &self.action) { make_list::RECEIPT_NO_TAKE_BACK } else { "cannot" })),
            "state": self.state.as_str(), "taken_back_unix": self.taken_back_unix,
        })
    }
}

/// What the shell knows when it writes one.
pub struct Draft<'a> {
    pub source: &'a str,
    pub claimed: &'a str,
    pub verified: &'a str,
    /// The verified agent id, or empty (see [`Receipt::agent`]).
    pub agent: &'a str,
    /// The OS sorted the caller as the built-in companion (see [`Receipt::companion`]).
    pub companion: bool,
    pub app: &'a str,
    pub action: &'a str,
    pub card: Option<&'a str>,
    pub args_sha: Option<&'a str>,
    pub sent: bool,
    pub object: Option<Object>,
    pub recipients: Vec<String>,
}

/// The action an app answers a take-back with, and the word its confirming reply carries, for what
/// `app`'s `action` made, pressed with the object's id and the key the app made for it. The only place
/// a take-back is named: adding an app is adding a row.
fn take_back_for(app: &str, action: &str, object: &Object, key: &str) -> Option<(TakeBack, &'static str)> {
    let (act, confirms) = match (app, action, object.kind.as_str()) {
        ("calendar", "add_event", "event") => ("take_back_event", "deleted"),
        // Notes moves it to the Trash, only while it still says what Y wrote; Email discards the draft, never a sent one (#1554).
        ("notes", "new_note", "note") => ("take_back_note", "trashed"),
        ("email", "compose", "draft") => ("take_back_draft", "discarded"),
        // An own correction (#2031) is its own object, so each one has a receipt: Calendar puts the earlier values back, only
        // while the event is exactly as that correction left it.
        ("calendar", "update_own_event", "correction") => ("take_back_correction", "restored"),
        _ => return None,
    };
    let key = Some(key).filter(|k| !k.is_empty() && k.len() <= 128 && k.chars().all(|c| c.is_ascii_hexdigit()))?;
    Some((TakeBack { app: app.into(), action: act.into(), args: json!({ "id": object.id, "key": key }) }, confirms))
}

/// Whether the action sends something out of this machine: mail, chat, and an event pushed to Google.
pub fn is_send(app: &str, action: &str) -> bool {
    (app == "shell" && matches!(action, "send_mail" | "send_chat_message")) || (app == "calendar" && action == "push_to_google")
}

/// Whether the action makes nothing: a web search or a page read asks, and what left the machine is in the web receipt. The
/// receipt of its card is not a thing Y made.
pub fn makes_nothing(app: &str, action: &str) -> bool {
    app == "shell" && matches!(action, "web_search_question" | "web_fetch_question")
}

/// An object id or label as kept: bounded, one line, no control characters; `None` when empty.
pub fn clean(text: &str) -> Option<String> {
    let hidden = |c: char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}');
    let t: String = text.chars().filter(|c| !hidden(*c)).take(FIELD_MAX).collect();
    (!t.trim().is_empty()).then_some(t)
}

/// The object an app's answer names (`{"object": {kind, id, label}}`), bounded, and the key the app made
/// for its take-back (`take_back.args.key`; empty when it gave none).
pub fn object_of(answer: &Value) -> Option<(Object, String)> {
    let o = answer.get("object")?;
    let object = Object { kind: clean(o["kind"].as_str()?)?, id: clean(o["id"].as_str()?)?, label: clean(o["label"].as_str().unwrap_or_default()).unwrap_or_default() };
    Some((object, answer["take_back"]["args"]["key"].as_str().unwrap_or_default().to_string()))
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
    Some(Receipt {
        id: text("id").filter(|i| !i.is_empty())?,
        unix: v["unix"].as_u64()?,
        at: text("at")?,
        source: text("source")?,
        claimed: text("claimed")?,
        verified: text("verified")?,
        agent: text("agent").unwrap_or_default(),
        companion: v["companion"].as_bool().unwrap_or(false),
        app: text("app")?,
        action: text("action")?,
        object,
        card: text("card"),
        take_back: None,
        key: None,
        state: if v["state"] == "sent" { State::Sent } else { State::Done },
        taken_back_unix: None,
        args_sha: text("args_sha"),
        recipients: v["recipients"].as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect()).unwrap_or_default(),
    })
}

/// The receipts in `path`, oldest first, with the lines that came later folded in.
fn fold(path: &Path) -> Vec<Receipt> {
    let Some(body) = read_bounded(path) else { return Vec::new() };
    fold_str(&body)
}

/// [`fold`] over a body already read.
fn fold_str(body: &str) -> Vec<Receipt> {
    let mut all: Vec<Receipt> = Vec::new();
    for v in body.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        match v["kind"].as_str() {
            Some("receipt") => all.extend(receipt_of(&v)),
            Some("object") => {
                let key = v["key"].as_str().unwrap_or_default().to_string();
                let (Some(id), Some((o, _))) = (v["id"].as_str(), object_of(&json!({ "object": v["object"] }))) else { continue };
                if let Some(r) = all.iter_mut().find(|r| r.id == id && r.object.is_none() && r.state == State::Done) {
                    // The take-back is derived from the table and the app's key, never read from the file.
                    r.take_back = take_back_for(&r.app, &r.action, &o, &key).map(|t| t.0);
                    (r.object, r.key) = (Some(o), Some(key));
                }
            }
            Some("taken_back") => {
                if let (Some(id), Some(at)) = (v["id"].as_str(), v["unix"].as_u64()) {
                    all.iter_mut().filter(|r| r.id == id && r.state == State::Done).for_each(|r| (r.state, r.taken_back_unix) = (State::TakenBack, Some(at)));
                }
            }
            Some("gone") => {
                if let Some(id) = v["id"].as_str() {
                    all.iter_mut().filter(|r| r.id == id && r.state == State::Done).for_each(|r| r.state = State::Gone);
                }
            }
            _ => {}
        }
    }
    all
}

/// `path`'s text, never through a link and never more than twice the size the file may grow to.
fn read_bounded(path: &Path) -> Option<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path).ok()?;
    let mut body = String::new();
    file.take(FILE_MAX * 2).read_to_string(&mut body).ok().map(|_| body)
}

/// What a checked read of the send records found (#1708). `Absent` is a first-use ledger that was never
/// written; every way the data could not be trusted is `Unreadable`, never an empty list.
#[derive(Debug)]
pub enum Checked {
    Read(Vec<Receipt>),
    Absent,
    Unreadable,
}

/// [`since`] that tells a missing first-use ledger from one that cannot be read, was cut short by the size
/// bound, or holds a line that is not valid JSON. Same no-follow, bounded read. Not cached: the caller
/// re-reads on a local-day rollover and when the file changes.
pub fn checked_since(since: u64) -> Checked {
    checked_since_at(&path(), since)
}

fn checked_since_at(file: &Path, since: u64) -> Checked {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut files: Vec<PathBuf> = renamed(file).into_iter().filter(|(at, _)| *at >= since).map(|(_, p)| p).collect();
    files.push(file.to_path_buf());
    let mut all: Vec<Receipt> = Vec::new();
    let mut any = false;
    for f in &files {
        let opened = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(f);
        let handle = match opened {
            Ok(h) => h,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Checked::Unreadable,
        };
        any = true;
        let mut body = String::new();
        // Read one byte past the bound so a file that does not fit is seen as truncated, not as a shorter one.
        if handle.take(FILE_MAX * 2 + 1).read_to_string(&mut body).is_err() || body.len() as u64 > FILE_MAX * 2 {
            return Checked::Unreadable;
        }
        for line in body.lines().filter(|l| !l.trim().is_empty()) {
            if serde_json::from_str::<Value>(line).is_err() {
                return Checked::Unreadable;
            }
        }
        all.extend(fold_str(&body));
    }
    if !any {
        return Checked::Absent;
    }
    all.retain(|r| r.unix >= since);
    Checked::Read(all)
}

/// The files renamed whole beside `live` (`receipts-<unix>.jsonl`), oldest first, with when each was renamed.
fn renamed(live: &Path) -> Vec<(u64, PathBuf)> {
    let mut files: Vec<(u64, PathBuf)> = Vec::new();
    for e in live.parent().map(std::fs::read_dir).and_then(Result::ok).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        files.extend(renamed_at(&name).map(|at| (at, e.path())));
    }
    files.sort();
    files
}

/// The live file and the files renamed from it since today began: every file a receipt of the day can be in.
fn day_files(file: &Path) -> Vec<PathBuf> {
    std::iter::once(file.to_path_buf()).chain(renamed(file).into_iter().rev().filter(|(at, _)| *at >= day_start()).map(|(_, p)| p)).collect()
}

/// When a file named `receipts-<unix>.jsonl` (or `receipts-<unix>-<n>.jsonl`, for a second in the same
/// second) was renamed; `None` for any other name, an archive (`.gz`) included.
fn renamed_at(name: &str) -> Option<u64> {
    name.strip_prefix("receipts-")?.strip_suffix(".jsonl")?.split('-').next()?.parse().ok()
}

/// Where a full `live` file goes: beside it, by the second, and by a counter when that name is taken.
fn renamed_name(live: &Path, unix: u64) -> PathBuf {
    let mut name = live.with_file_name(format!("receipts-{unix}.jsonl"));
    let mut n = 0u32;
    while name.symlink_metadata().is_ok() {
        n += 1;
        name = live.with_file_name(format!("receipts-{unix}-{n}.jsonl"));
    }
    name
}

/// Gzip the renamed files beyond the newest [`PLAIN_KEPT`] to `<name>.gz` beside them, and remove the plain
/// copy once the archive is whole: nothing is lost, and the folder stops growing at full size.
fn compress_old(live: &Path, today_start: u64) {
    use flate2::{write::GzEncoder, Compression};
    // Never a file renamed today: a receipt in it can still be taken back, and the day's sentence reads it.
    let all: Vec<(u64, PathBuf)> = renamed(live).into_iter().filter(|(at, _)| *at < today_start).collect();
    for (_, plain) in all.iter().take(all.len().saturating_sub(PLAIN_KEPT)) {
        let Ok(body) = std::fs::read(plain) else { continue };
        let archive = PathBuf::from(format!("{}.gz", plain.display()));
        let made = private_file(&archive, false).and_then(|f| {
            let mut gz = GzEncoder::new(f, Compression::default());
            gz.write_all(&body)?;
            gz.finish()?.sync_all()
        });
        match made {
            Ok(()) => drop(std::fs::remove_file(plain)),
            Err(e) => tracing::warn!(error = %e, "could not compress a renamed receipts file"),
        }
    }
}

/// Local midnight today, as unix seconds.
fn day_start() -> u64 {
    use chrono::{Local, TimeZone};
    let now = Local::now();
    Local.from_local_datetime(&now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default()).earliest().map_or(0, |t| t.timestamp().max(0) as u64)
}

/// One line added to a file that is already there, whatever its name: no rotation. For a fact about a
/// receipt that sits in a renamed file.
fn append_in_place(path: &Path, line: &Value) -> std::io::Result<()> {
    // `receipts_today` may have read a file other than the live one: let it read again.
    *INDEX.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let mut file = private_file(path, true)?;
    writeln!(file, "{line}")?;
    file.sync_all()
}

fn append(path: &Path, line: &Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        private_dir(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > FILE_MAX) {
        std::fs::rename(path, renamed_name(path, crate::mind_mode::unix_now()))?;
        compress_old(path, day_start());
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
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    write_unlocked(path, d)
}

/// [`write_at`] for a caller that holds `WRITING` (the lock is not re-entrant).
fn write_unlocked(path: &Path, d: Draft<'_>) -> Option<String> {
    let id = Some(random_id()).filter(|i| !i.is_empty())?;
    let object = d.object.filter(|_| !d.sent);
    let recipients: Vec<&String> = d.recipients.iter().take(RECIPIENTS_MAX).collect();
    let line = json!({
        "kind": "receipt", "id": id, "unix": crate::mind_mode::unix_now(), "at": crate::app_context::current_time_hhmm(),
        "source": d.source, "claimed": d.claimed, "verified": d.verified, "agent": d.agent, "companion": d.companion, "app": d.app, "action": d.action,
        "object": object.as_ref().map(|o| json!({ "kind": o.kind, "id": o.id, "label": o.label })),
        "card": d.card, "args_sha": d.args_sha, "recipients": recipients,
        "state": if d.sent { "sent" } else { "done" },
    });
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

/// An unasked action was logged (beside `AuditEntry`): its receipt, with no object until the caller's
/// report brings one. A send run without asking (full bypass) is a send all the same.
pub fn unasked(entry: &crate::mind_mode::AuditEntry, args: &Value) {
    let sent = is_send(&entry.app, &entry.action);
    let recipients = if sent { recipients_of(args) } else { Vec::new() };
    write(Draft { source: "unasked", claimed: &entry.requester, verified: &entry.verified.line, agent: &entry.verified.agent, companion: false, app: &entry.app, action: &entry.action, card: None, args_sha: Some(&entry.args_sha), sent, object: None, recipients });
}

/// A grant was spent (beside `approvals::record_line`). A mail or a chat message is a send; everything
/// else is done.
pub fn grant_spent(id: &str, app: &str, action: &str, args: &Value) {
    let card = crate::approvals::card(id);
    let (claimed, verified, agent) = card.as_ref().map(|c| (c.requester.as_str(), c.verified.line.as_str(), c.verified.agent.as_str())).unwrap_or(("", "", ""));
    let sent = is_send(app, action);
    let recipients = if sent { recipients_of(args) } else { Vec::new() };
    let sha = crate::unasked_audit::sha_of(args);
    write(Draft { source: "grant", claimed, verified, agent, companion: false, app, action, card: Some(id), args_sha: Some(&sha), sent, object: None, recipients });
}

/// A prepare job ended having written something (`prepare_work`): one receipt per folder, no
/// take-back (the folder's own Discard is the card's button).
pub fn prepared(title: &str, folder: &str) {
    let label = clean(title).unwrap_or_default();
    write(Draft { source: "prepared", claimed: "prepare for me", verified: "the shell's own job", agent: "", companion: false, app: "prepare", action: "prepare_for_me", card: None, args_sha: None, sent: false, object: Some(Object { kind: "folder".into(), id: clean(folder).unwrap_or_default(), label }), recipients: Vec::new() });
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

/// Today's receipts, oldest first, from `since` (unix seconds).
pub fn since(since: u64) -> Vec<Receipt> {
    let file = path();
    let meta = std::fs::metadata(&file).ok();
    let seen: Seen = (file.clone(), since, meta.as_ref().map_or(0, |m| m.len()), meta.and_then(|m| m.modified().ok()), renamed(&file).len());
    let mut kept = INDEX.lock().unwrap_or_else(|e| e.into_inner());
    // Read again only when the live file or the renamed files changed.
    if let Some((had, all)) = kept.as_ref().filter(|(had, _)| *had == seen) {
        let _ = had;
        return all.clone();
    }
    let all = since_at(&file, since);
    *kept = Some((seen, all.clone()));
    all
}

/// The live file's receipts from `since`, and those of any file renamed whole (`receipts-<unix>.jsonl`)
/// at or after it, which may hold some of the same day.
fn since_at(file: &Path, since: u64) -> Vec<Receipt> {
    let mut all: Vec<Receipt> = renamed(file).iter().filter(|(at, _)| *at >= since).flat_map(|(_, p)| fold(p)).collect();
    all.extend(fold(file));
    all.retain(|r| r.unix >= since);
    all
}

/// The action's own answer in what a press returns: the call's `result` carries it under its own `result`
/// (the app's reply beside its view), and a stand-in or a direct call may hand it bare.
fn answer_of(reply: &Value) -> &Value {
    reply.get("result").filter(|r| r.is_object()).unwrap_or(reply)
}

/// What an error from `press` starts with when nothing was sent to the app (so there is nothing to check).
pub const NOT_PRESSED: &str = "Nothing was pressed: ";

/// What every take-back that is not known to have worked says last.
const CHECK: &str = "Check whether it is still there";

/// Press the take-back recorded for receipt `id`. `press` sends the app its action (it is
/// `wire::app_act::press_blocking`). Refused, with nothing pressed, when the id is not a receipt of
/// ours, when it is not `done`, when it has no take-back, when the take-back is not the one the table
/// names for that app, action and object, or when the same receipt is being pressed now. Marked only
/// on the app's confirming reply; any other reply leaves the receipt as it was.
///
/// `remove_copy` removes the Google copy of an event that was pushed (`record_left` named it): Take back is the
/// person's own press, so it is their word for that too. When it cannot, the local removal stands and the words
/// say the copy is still there; "Taken back" is never said over a copy that exists.
pub fn take_back(id: &str, press: &dyn Fn(&TakeBack) -> Result<Value, String>, remove_copy: &dyn Fn(&str) -> Result<(), String>) -> Result<String, String> {
    take_back_with(&path(), id, press, remove_copy)
}

#[cfg(test)]
fn take_back_at(file: &Path, id: &str, press: &dyn Fn(&TakeBack) -> Result<Value, String>) -> Result<String, String> {
    take_back_with(file, id, press, &|_| Err("no Google account in this test".into()))
}

fn take_back_with(file: &Path, id: &str, press: &dyn Fn(&TakeBack) -> Result<Value, String>, remove_copy: &dyn Fn(&str) -> Result<(), String>) -> Result<String, String> {
    let (receipt, tb, confirms, kept_in) = {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        // In the live file, or in a file renamed since today began (the day's receipts are all takeable back).
        let files = day_files(file);
        let (receipt, kept_in) = files.iter().find_map(|f| Some((fold(f).into_iter().find(|r| !id.is_empty() && r.id == id)?, f.clone()))).ok_or("There is no receipt with that id.")?;
        match receipt.state {
            State::TakenBack => return Err("That has been taken back already.".into()),
            State::Sent => return Err("That has left this machine and cannot be taken back.".into()),
            State::Gone => return Err("That is no longer there, so there is nothing to take back.".into()),
            State::Done => {}
        }
        // Derived from the table and the app's key, whatever the file holds: nothing else is pressed.
        let (named, confirms) = receipt.object.as_ref().zip(receipt.key.as_deref()).and_then(|(o, k)| take_back_for(&receipt.app, &receipt.action, o, k)).ok_or("That cannot be taken back.")?;
        let mut pressing = PRESSING.lock().unwrap_or_else(|e| e.into_inner());
        if pressing.iter().any(|p| p == id) {
            return Err("That is being taken back now.".into());
        }
        pressing.push(id.to_string());
        (receipt, named, confirms, kept_in)
    };
    let reply = press(&tb);
    let result = match reply.as_ref().map(answer_of) {
        Ok(a) if !a[confirms].is_null() => {
            // The words are the app's own reply (the real title), never a label from anywhere else.
            let what = clean(a[confirms].as_str().unwrap_or("it")).unwrap_or_else(|| "it".into());
            // The lock is held to read where the copy went and let go before Google is asked: a slow network
            // must never hold up every other receipt (and the shell with it).
            let copy = {
                let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
                receipt.object.as_ref().and_then(|o| copy_of(file, &receipt.app, &o.id))
            };
            let said = match copy.as_deref().map(remove_copy) {
                None => format!("Taken back: {what}."),
                Some(Ok(())) => format!("Taken back: {what}. Its copy in Google Calendar is removed too."),
                Some(Err(why)) => {
                    tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "the Google copy of a taken-back event could not be removed");
                    format!("Removed here: {what}. The copy in Google Calendar is still there; remove it there.")
                }
            };
            let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
            let line = json!({ "kind": "taken_back", "id": receipt.id, "unix": crate::mind_mode::unix_now() });
            append_in_place(&kept_in, &line).map(|()| said).map_err(|e| format!("It was taken back, but the receipt could not be marked ({e})."))
        }
        // The app's structured word that the object is not there (`gone: true`, never a phrase in a sentence a
        // helper's title could forge): whatever was pressed before, there is nothing left to take back.
        Ok(a) if a["gone"] == true => {
            let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
            let marked = append_in_place(&kept_in, &json!({ "kind": "gone", "id": receipt.id, "unix": crate::mind_mode::unix_now() }));
            Err(format!("{} says that is no longer there, so there is nothing to take back{}.", tb.app(), if marked.is_ok() { "" } else { " (the receipt could not be marked)" }))
        }
        // The app answered, with no word that it was done: not known either way, and said so.
        Ok(_) => Err(format!("{} answered, but not that it was taken back. {CHECK}; the receipt stays as it was.", tb.app())),
        // A timeout or any other error: the app may have started the removal, so the person is told to look.
        Err(why) if why.starts_with(NOT_PRESSED) => Err(why.clone()),
        Err(why) => Err(format!("{why} {CHECK}; the receipt stays as it was.")),
    };
    PRESSING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != id);
    result
}

#[cfg(test)]
#[path = "receipts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "receipts_make_tests.rs"]
mod make_tests;
