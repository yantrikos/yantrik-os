//! A note made in one sentence, with no AI (#1989): "make a note called Groceries with milk, eggs and bread".
//!
//! **The sentences, exactly these and no others:** `make|create a [new] note called|named {title} [with {things}]`,
//! `new note called|named {title} [with {things}]` and `note: {title}`.
//!
//! **Silence before a wrong act.** Anything not exactly that is the mind's, whole. The title is one to eight plain words
//! kept as they were typed ([`text::note_title`]). The things are plain items split at commas and at the last "and" only when
//! a comma was said ([`text::note_items`]): a name, a time, a word that points, "from my last email", a question, or a second
//! order ("... and send it to Ravi") is more than a list, and none of it is done here. A title that is taken is never written
//! over and never made twice: with a mind it is the mind's to ask about; without one the line says so.
//!
//! What is made can be taken back with one press (the line's Undo): Notes' own take-back for exactly that note.

use serde_json::json;

use crate::pattern;
use crate::text;
use crate::words::{self, Word};
use crate::{done, step, Answer, World, MADE};

/// How it is said. The second of each pair has the things.
pub(crate) const PATTERNS: &[&str] = &[
    "make|create a [new] note called|named {title}",
    "make|create a [new] note called|named {title} with {things}",
    "new note called|named {title}",
    "new note called|named {title} with {things}",
    "note: {title}",
];

/// Whether the sentence has the shape of one of these, found without reading the machine.
pub fn shape(words: &[Word], now: chrono::NaiveDateTime) -> bool {
    PATTERNS.iter().any(|p| !pattern::fits(p, words, now).is_empty())
}

/// What the sentence comes to, or `None` when it is not of this shape at all. A sentence of the shape that is not plainly a
/// title and a list is `Some(NotMine)`: nothing else reads it as another thing.
pub fn read(words: &[Word], world: &dyn World) -> Option<Answer> {
    let now = world.now();
    let mut seen: Vec<(String, Vec<String>)> = Vec::new();
    let mut shaped = false;
    for p in PATTERNS {
        for fit in pattern::fits(p, words, now) {
            shaped = true;
            let title = fit.text("title");
            let things = fit.text("things");
            if !text::note_title(title) {
                continue;
            }
            let items = if things.is_empty() { Some(Vec::new()) } else { text::note_items(things) };
            if let Some(items) = items {
                let one = (title.to_string(), items);
                if !seen.contains(&one) {
                    seen.push(one);
                }
            }
        }
    }
    if !shaped {
        return None;
    }
    let [(title, items)] = &seen[..] else { return Some(Answer::NotMine) };
    Some(make(title, items, world))
}

fn make(title: &str, items: &[String], world: &dyn World) -> Answer {
    let Some(notes) = world.notes() else { return Answer::NotMine };
    let key = words::key(title);
    if key.is_empty() {
        return Answer::NotMine;
    }
    if notes.iter().any(|t| words::key(t) == key) {
        // Never written over and never made twice. A mind may know what is meant; without one, the line says so.
        if world.a_mind_can_think() {
            return Answer::NotMine;
        }
        return Answer::Tell(format!("There is already a note called \u{201c}{title}\u{201d}.\nSay \u{201c}open the note {title}\u{201d} to see it."));
    }
    // One thing with no comma may be a request ("Poem with three verses", "Meeting with dana"): with a mind it is the mind's to read;
    // without one, the note is made with that one line.
    if items.len() == 1 && world.a_mind_can_think() {
        return Answer::NotMine;
    }
    let body: String = items.iter().map(|i| format!("- {i}\n")).collect();
    let mut args = json!({ "title": title });
    if !body.is_empty() {
        args["text"] = json!(body);
    }
    let things = match items.len() {
        0 => String::new(),
        1 => ", with 1 thing".to_string(),
        n => format!(", with {n} things"),
    };
    done(
        vec![step("notes", "new_note", args)],
        format!("Made {title}{things}."),
        // Notes' own take-back for exactly this note, which only Notes can make: the shell fills it in once the note is made.
        vec![step("notes", "take_back_note", json!({ "from": MADE }))],
    )
}
