//! Files opened at a folder, with no AI (#1989): "open Files and show me what's in Documents", "show my downloads",
//! "what's in my downloads folder", "open documents".
//!
//! **The folders are the person's own, at the top of their home, by exact name** (lower case or not: `Documents` is
//! `documents`; nothing else is the same). A path, a folder in a folder, a hidden one, one that is not there, a second
//! thing said ("... and delete the old ones") or a name that is also a note is not taken here. "Open X" with an app of that
//! name is the app's, as it was; a name that is a note's is the mind's.
//!
//! Nothing is changed: Files is shown at the folder, as a press on it does, and there is no Undo.

use serde_json::json;

use crate::pattern;
use crate::words::{self, Word};
use crate::{done, step, Answer, World};

/// How it is said.
pub(crate) const PATTERNS: &[&str] = &[
    "open files and show [me] what's in [my|the] {f} [folder]",
    "open files and show [me] what is in [my|the] {f} [folder]",
    "show [me] what's in [my|the] {f} [folder]",
    "show [me] what is in [my|the] {f} [folder]",
    "what's in [my|the] {f} [folder]",
    "what is in [my|the] {f} [folder]",
    // "show the desktop" is a window gesture: a folder needs "my", "folder", "files in" or "what's in".
    "show [me] my {f} [folder]",
    "show [me] [the] {f} folder",
    "show [me] [the] files in [my|the] {f} [folder]",
    "open [my|the] {f} folder",
    OPEN_ONLY,
];

/// The one way of saying it that is an app's too. Said so, a name that is also an app's is the app's ("open downloads"); every
/// other way asks for what is in a folder, whatever app has that name. The writing app is called `documents` inside, so on a
/// real desktop the first run's own offer, "Open Files and show me what's in Documents", was not taken (25 Dec 2026).
const OPEN_ONLY: &str = "open [my|the] {f}";

/// An app whose inner name nobody sees: it is yDoc on the screen, so "open documents" means the folder.
const NOT_SEEN_AS: &str = "documents";

/// Whether the sentence has the shape of one of these, found without reading the machine.
pub fn shape(words: &[Word], now: chrono::NaiveDateTime) -> bool {
    let plain = words::without_question(words);
    [Some(words.to_vec()), plain].into_iter().flatten().any(|w| PATTERNS.iter().any(|p| !pattern::fits(p, &w, now).is_empty()))
}

/// What the sentence comes to, or `None` when it is not this file's (the rest of the crate then reads it as it always did).
pub fn read(words: &[Word], world: &dyn World) -> Option<Answer> {
    let now = world.now();
    // A question mark ends a question; a statement has none.
    let asked = words::without_question(words).filter(|w| matches!(w[0].low.as_str(), "what's" | "what"));
    let words = asked.as_deref().unwrap_or(words);
    let mut said: Vec<String> = Vec::new();
    let mut a_folder_was_asked_for = false;
    for p in PATTERNS {
        for fit in pattern::fits(p, words, now) {
            a_folder_was_asked_for |= *p != OPEN_ONLY;
            let f = fit.text("f").to_string();
            if !said.contains(&f) {
                said.push(f);
            }
        }
    }
    if said.is_empty() {
        return None;
    }
    let folders = world.folders()?;
    let mut hits: Vec<&String> = Vec::new();
    for f in &said {
        let key = words::exact(f);
        for name in folders.iter().filter(|n| words::exact(n) == key) {
            if !hits.contains(&name) {
                hits.push(name);
            }
        }
    }
    let [name] = hits[..] else { return if hits.is_empty() { None } else { Some(Answer::NotMine) } };
    // A name that is an app's is the app's, as it was.
    let key = words::exact(name);
    if !a_folder_was_asked_for && key != words::exact(NOT_SEEN_AS) && world.apps().is_some_and(|apps| apps.iter().any(|(_, label)| words::exact(label) == key)) {
        return None;
    }
    // Two things of one name, or a sentence that is itself the title of a note or an event: the mind's.
    let Some(notes) = world.notes() else { return Some(Answer::NotMine) };
    if notes.iter().any(|t| words::exact(t) == key) || crate::clash(words, world) {
        return Some(Answer::NotMine);
    }
    Some(done(vec![step("files", "go", json!({ "name": name }))], format!("Files is open at {name}."), vec![]))
}
