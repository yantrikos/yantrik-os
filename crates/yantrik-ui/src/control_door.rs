//! `door_changes` and `import_from_door`: the shell's two actions on a door (#1448, slice 2 of the
//! Doors epic #1443). No action here opens a door; that waits for #1447.
//!
//! - `door_changes door=<id>` is `standard`: it only reads. The files of the door and their hunks,
//!   with the exact text.
//! - `import_from_door door=<id> change=<hunk id>` is `dangerous` and **asked every time**
//!   (`.always_asks()`, on `ALWAYS_ASKED`): no session or standing rule covers it, and only the
//!   person's press on the card runs it. It is the one trusted way a change leaves a door.
//!
//! # What the card shows, and why it is whole
//!
//! The card says the exact new text, the real file's path and "This replaces lines N-M of <file>".
//! The approvals store cuts every explanation to [`EXPLAINED_CHARS`], and a card that cut the text
//! would let the person allow what they did not read. So the whole sentence (preamble, path, line
//! range and new text) is measured against that very constant, and a change whose sentence would
//! be cut is refused: the card says so, the handler refuses on a press, and the way out is to
//! split the change inside the door. Control, direction and backslash characters are shown as
//! escapes so the text on the card cannot hide what it is.
//!
//! # Nothing is diffed on the UI thread
//!
//! A door app writes `work/` as it likes, so the diff is run only on a worker, by `door_changes`
//! (through `answer_later`), which leaves what it found in [`SEEN`]. The card's `explain` and the
//! import read that; a change `door_changes` has not shown is refused with "ask door_changes
//! first". What a card showed is recorded there with the sha256 of its new text, and the import
//! refuses if the change it finds after the press hashes differently.
//!
//! The importer itself is `yantrik_door::import`; this file only asks and answers. The receipt
//! names the card by the request id the dispatch spent (`grant_id`).

use crate::approvals::EXPLAINED_CHARS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface, Param};
use yantrik_door::changes::{changes, Hunk};
use yantrik_door::{import, Door};

pub const CHANGES: &str = "door_changes";
pub const IMPORT: &str = "import_from_door";
/// How many changes the shell remembers having shown, oldest dropped first.
const SEEN_MAX: usize = 256;

/// What `door_changes` found about one change, kept for the card and the import.
#[derive(Clone)]
struct Seen {
    door: String,
    change: String,
    /// The whole card sentence, or why there is none (too long to show whole).
    card: Result<String, String>,
    /// The sha256 of the exact new text the card carries.
    new_sha256: String,
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

fn remember(seen: Seen) {
    let mut all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|s| !(s.door == seen.door && s.change == seen.change));
    all.push(seen);
    let over = all.len().saturating_sub(SEEN_MAX);
    all.drain(..over);
}

fn seen(door: &str, change: &str) -> Result<Seen, String> {
    let all = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|s| s.door == door && s.change == change).cloned().ok_or_else(|| {
        "this change has not been read yet: ask for door_changes on this door first, so it is read once, off the UI thread, and shown whole".to_string()
    })
}

fn changes_spec() -> Action {
    Action::new(
        CHANGES,
        "List what changed inside a door: for each file of the door, its changes (hunks) with an id, the lines of the start copy they cover and the exact old and new text. Read only; changes nothing",
    )
    .arg(Param::text("door").describe("The door's id, as the door's own listing gives it"))
}

fn import_spec() -> Action {
    Action::new(
        IMPORT,
        "Bring ONE change from a door into the real file, after the person presses Allow on a card that shows the exact new text, the real file's path and the lines it replaces. The real file is replaced only if it is unchanged since the door opened and the change is still the door's current one; otherwise nothing is written. Answers with the receipt. Dangerous: it changes the person's own file, so it asks every time",
    )
    .risk("dangerous")
    // Asked on a card in every mode but full bypass, and no rule answers it.
    .always_asks()
    .arg(Param::text("door").describe("The door's id"))
    .arg(Param::text("change").describe("The change's id, from door_changes"))
    .explain(explain)
}

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface
        .action(changes_spec(), |args| {
            let (home, door) = (home()?, text(args, "door").to_string());
            // The diff of a file a door app wrote runs on a worker, never on the UI thread.
            answer_later(move || changes_json(&home, &door))
                .map(|()| json!({ "answering": "off the UI thread" }))
                .map_err(|_| "the shell has no worker free to answer this; ask again".to_string())
        })
        .action(import_spec(), |args| {
            let (door, change) = (text(args, "door").to_string(), text(args, "change").to_string());
            // Read here, on the dispatch's thread: the answer is made on a worker that has no dispatch.
            let card = yantrik_app_runtime::grant_id::granted_request_id();
            let home = home()?;
            answer_later(move || import_json(&home, &door, &change, card))
                .map(|()| json!({ "answering": "off the UI thread" }))
                .map_err(|_| "the shell has no worker free to answer this; ask again".to_string())
        })
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default()
}

fn home() -> Result<PathBuf, String> {
    yantrik_ipc_contracts::home_paths::outside_view::account_home()
}

/// The door's folder from its id: 32 hex characters and nothing else, so an id cannot name a path.
fn door_in(home: &Path, id: &str) -> Result<Door, String> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{id:?} is not a door id"));
    }
    Door::load(&Door::root_for(home).join(id)).map_err(|e| format!("no such door: {e}"))
}

fn changes_json(home: &Path, id: &str) -> Result<Value, String> {
    let door = door_in(home, id)?;
    let files: Vec<Value> = changes(&door)
        .into_iter()
        .map(|f| match f.hunks {
            Ok(hunks) => {
                let real = real_path_of(&door, &f.file);
                for h in &hunks {
                    remember(Seen {
                        door: door.id.clone(),
                        change: h.id.clone(),
                        card: card_of(&real, h),
                        new_sha256: h.new_sha256(),
                    });
                }
                json!({ "file": f.file, "text": true, "changes": hunks.iter().map(hunk_json).collect::<Vec<_>>() })
            }
            Err(why) => json!({ "file": f.file, "text": false, "changes": [], "note": why }),
        })
        .collect();
    Ok(json!({ "door": door.id, "files": files }))
}

fn hunk_json(h: &Hunk) -> Value {
    json!({
        "change": h.id,
        "lines": h.old_range().map(|(a, b)| format!("{a}-{b}")),
        "what": h.where_it_lands(),
        "old_at": h.old_at,
        "old": h.old_lines.concat(),
        "new": h.new_lines.concat(),
    })
}

fn import_json(home: &Path, id: &str, change: &str, card: Option<String>) -> Result<Value, String> {
    let door = door_in(home, id)?;
    // Whole or not at all: what the person read on the card is all of what lands. A change whose
    // card would have been cut is refused here too, whatever was pressed.
    let known = seen(&door.id, change)?;
    known.card?;
    let receipt = import::import_shown(&door, home, change, card, &known.new_sha256)?;
    match receipt.reason.clone() {
        None => Ok(json!({ "receipt": receipt })),
        Some(why) => Err(format!("{why}. A receipt with ok:false was written to the door's receipts.jsonl.")),
    }
}

fn too_long(h: &Hunk) -> String {
    format!(
        "This change is more than a card can show whole ({} new lines in {}), so it will be refused and nothing will be written. Split it inside the door into smaller changes (save the file between them, with an unchanged line between the parts), then ask again.",
        h.new_lines.len(),
        shown(&h.file)
    )
}

/// Text as a card shows it: control and direction characters as `\u{..}` and the backslash as
/// `\\`, so nothing is hidden and an escape on the card can only be one the card made.
fn shown(s: &str) -> String {
    s.chars()
        .map(|c| {
            let odd = (c.is_control() && !matches!(c, '\n' | '\t')) || crate::approvals::is_format_char(c);
            if odd {
                format!("\\u{{{:04x}}}", c as u32)
            } else if c == '\\' {
                "\\\\".to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn real_path_of(door: &Door, file: &str) -> String {
    door.manifest
        .files
        .iter()
        .find(|e| e.name == file)
        .map(|e| shown(&e.real_path.display().to_string()))
        .unwrap_or_default()
}

/// The card's whole sentence for one change, or the sentence for a change it cannot hold whole.
/// Measured as the store will see it: the approvals store cuts an explanation to
/// [`EXPLAINED_CHARS`] after the shell has flattened its whitespace, which only ever shortens it,
/// so a sentence that fits here before that fits there.
fn card_of(real: &str, hunk: &Hunk) -> Result<String, String> {
    let new = shown(&hunk.new_lines.concat());
    let new = if new.is_empty() { "(nothing: the lines are removed)".to_string() } else { new };
    let said = format!(
        "A change made inside a door will be written into your real file `{real}`. {}. The new text is exactly:\n{new}",
        shown(&hunk.where_it_lands())
    );
    if said.chars().count() > EXPLAINED_CHARS {
        return Err(too_long(hunk));
    }
    Ok(said)
}

/// The card: where it lands, the real path, and the exact new text. Read from what `door_changes`
/// found on a worker; it diffs nothing itself.
fn explain(args: &Value) -> String {
    let Ok(home) = home() else { return "This will be refused: there is no home to read the door from.".into() };
    explain_in(&home, args)
}

fn explain_in(home: &Path, args: &Value) -> String {
    let door = match door_in(home, text(args, "door")) {
        Ok(d) => d,
        Err(why) => return format!("This will be refused: {why}."),
    };
    match seen(&door.id, text(args, "change")) {
        Ok(s) => s.card.unwrap_or_else(|why| why),
        Err(why) => format!("This will be refused: {why}."),
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "control_door_tests.rs"]
mod tests;
