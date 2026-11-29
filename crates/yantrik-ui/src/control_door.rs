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
//! A card that cut the text would let the person allow what they did not read, so a change whose
//! new text does not fit on a card whole ([`CARD_CHARS`]) is refused by the handler, and the card
//! says so: take it in smaller parts. Control and direction characters are shown as `\u{..}`
//! escapes so the text on the card cannot hide what it is.
//!
//! The importer itself is `yantrik_door::import`; this file only asks and answers. The receipt
//! names the card by the request id the dispatch spent (`grant_id`).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use yantrik_app_runtime::control::{answer_later, Action, App as ControlSurface, Param};
use yantrik_door::changes::{changes, changes_of_file, Hunk};
use yantrik_door::{import, Door};

pub const CHANGES: &str = "door_changes";
pub const IMPORT: &str = "import_from_door";
/// The most characters of new text a card shows, and so the most one import takes.
const CARD_CHARS: usize = 1500;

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
            let home = home()?;
            changes_json(&home, text(args, "door"))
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
            Ok(hunks) => json!({ "file": f.file, "text": true, "changes": hunks.iter().map(hunk_json).collect::<Vec<_>>() }),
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

/// The hunk the card is about, from the door as it is now.
fn hunk_of(door: &Door, change: &str) -> Result<Hunk, String> {
    let file = change.rsplitn(3, '#').nth(2).ok_or("that is not a change id")?;
    changes_of_file(door, file)?
        .into_iter()
        .find(|h| h.id == change)
        .ok_or_else(|| "this change is no longer the door's current one".to_string())
}

fn import_json(home: &Path, id: &str, change: &str, card: Option<String>) -> Result<Value, String> {
    let door = door_in(home, id)?;
    // Whole or not at all: what the person read on the card is all of what lands.
    let hunk = hunk_of(&door, change)?;
    if shown(&hunk.new_lines.concat()).chars().count() > CARD_CHARS {
        return Err(too_long(&hunk));
    }
    let receipt = import::import_one(&door, home, change, card)?;
    match receipt.reason.clone() {
        None => Ok(json!({ "receipt": receipt })),
        Some(why) => Err(format!("{why}. A receipt with ok:false was written to the door's receipts.jsonl.")),
    }
}

fn too_long(h: &Hunk) -> String {
    format!(
        "This change puts {} lines into {}, more than a card can show whole, so it will be refused. Take it in smaller parts.",
        h.new_lines.len(),
        h.file
    )
}

/// Text as a card shows it: control and direction characters as `\u{..}`, so nothing is hidden.
fn shown(s: &str) -> String {
    s.chars()
        .map(|c| {
            let odd = (c.is_control() && !matches!(c, '\n' | '\t')) || crate::approvals::is_format_char(c);
            if odd { format!("\\u{{{:04x}}}", c as u32) } else { c.to_string() }
        })
        .collect()
}

/// The card: where it lands, the real path, and the exact new text.
fn explain(args: &Value) -> String {
    let Ok(home) = home() else { return "This will be refused: there is no home to read the door from.".into() };
    explain_in(&home, args)
}

fn explain_in(home: &Path, args: &Value) -> String {
    let door = match door_in(home, text(args, "door")) {
        Ok(d) => d,
        Err(why) => return format!("This will be refused: {why}."),
    };
    let hunk = match hunk_of(&door, text(args, "change")) {
        Ok(h) => h,
        Err(why) => return format!("This will be refused: {why}."),
    };
    if shown(&hunk.new_lines.concat()).chars().count() > CARD_CHARS {
        return too_long(&hunk);
    }
    let real = door
        .manifest
        .files
        .iter()
        .find(|e| e.name == hunk.file)
        .map(|e| shown(&e.real_path.display().to_string()))
        .unwrap_or_default();
    let new = shown(&hunk.new_lines.concat());
    let new = if new.is_empty() { "(nothing: the lines are removed)".to_string() } else { new };
    format!(
        "A change made inside a door will be written into your real file `{real}`. {}. The new text is exactly:\n{new}",
        hunk.where_it_lands()
    )
}

#[cfg(all(test, target_os = "linux"))]
#[path = "control_door_tests.rs"]
mod tests;
