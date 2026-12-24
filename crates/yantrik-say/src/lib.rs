//! Everyday commands with no AI (#1931): a sentence the person typed or said becomes the exact action
//! it names, or it is not this crate's and goes to the mind as it always did.
//!
//! **Silence before a wrong act.** A sentence is taken only when every word of it is accounted for,
//! every name in it is one that exists, and one reading is left. Two things with one name are asked
//! about. Nothing is guessed, corrected or completed.
//!
//! **Few commands, none of them guessed.** A sentence is one of a short list said in one way, with
//! names said whole and times said plainly; everything else is for the mind. No window, no file, no
//! move of an event (#1931, round 2).
//!
//! **Only what the person can undo, and nothing that leaves the machine.** No delete, no send, no
//! payment, no account and no power-off: those stay with their own buttons and cards.
//!
//! **Only the person's own words.** The caller passes what was typed or spoken at the desktop, never a
//! message from a program, a mail or a mind; this crate cannot tell them apart.

mod pattern;
pub mod text;
pub mod lane;
pub mod library;
pub mod when;
pub mod words;

pub use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime};
use pattern::Fit;
use serde_json::{json, Value};

/// One act on one app, as `app.act` takes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub app: &'static str,
    pub action: &'static str,
    pub args: Value,
}

/// What a sentence comes to.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Do these in order, stop at the first that fails, and say `done` only when all have settled.
    Do { steps: Vec<Step>, done: String, undo: Option<Step> },
    /// Read one day of the calendar and say what is on it.
    Day(NaiveDate),
    /// The sentence is understood and one thing is open: this question, and nothing is done.
    Ask(String),
    /// For the mind.
    NotMine,
}

/// An event as the calendar holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub date: NaiveDate,
    /// `None` for one that lasts all day.
    pub time: Option<NaiveTime>,
    /// Whether moving it is more than moving it: it repeats, or other people are in it.
    pub shared_or_repeats: bool,
}

/// The machine as it is now. Each list is asked for only when a sentence needs it.
///
/// **A list is whole or it is `None`.** One that was cut short, or that holds something that could not
/// be read, is `None`: the only "Dentist" in half a calendar may be the wrong one, and "nothing on
/// Monday" from a list with an entry dropped is untrue (both seen on VM 541, 24 December).
pub trait World {
    fn now(&self) -> NaiveDateTime;
    /// The names `open_app` takes, each with what the person calls it.
    fn apps(&self) -> Option<Vec<(String, String)>>;
    /// Titles of the notes, Trash left out.
    fn notes(&self) -> Option<Vec<String>>;
    /// The text of one note.
    fn note_text(&self, title: &str) -> Option<String>;
    /// Events from today on.
    fn events(&self) -> Option<Vec<Event>>;
    /// The output volume now, 0 to 100.
    fn volume(&self) -> Option<i64>;
    /// Whether the sound is muted now.
    fn muted(&self) -> Option<bool> {
        None
    }
    /// The screen's brightness now, 0 to 100.
    fn brightness(&self) -> Option<i64> {
        None
    }
    /// Whether Do Not Disturb is on now.
    fn quiet(&self) -> Option<bool> {
        None
    }
    /// Whether the dark style is on now.
    fn dark(&self) -> Option<bool> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Open,
    /// "open the note <title>": the words after `note` are the title.
    OpenNote,
    /// "open the <title> note": `note` said by the person is first tried as part of the title.
    OpenNoteLast,
    Volume,
    VolumeBy(i64),
    Mute(bool),
    Brightness,
    BrightnessBy(i64),
    Lock,
    Quiet(bool),
    Dark(bool),
    AddToNote,
    NewNote,
    Day,
    AddEvent,
    Remind,
}

/// How each is said. The whole list: a sentence that is not one of these, said like this, is not
/// this crate's.
const PHRASES: &[(Do, &[&str])] = &[
    (Do::Open, &["open {app}"]),
    (Do::OpenNote, &["open the note {note}"]),
    (Do::OpenNoteLast, &["open the {note} note"]),
    (Do::Volume, &["volume {n}", "set the volume to {n}"]),
    (Do::VolumeBy(10), &["volume up", "turn the volume up"]),
    (Do::VolumeBy(-10), &["volume down", "turn the volume down"]),
    (Do::Mute(true), &["mute the sound"]),
    (Do::Mute(false), &["unmute the sound"]),
    (Do::Brightness, &["brightness {n}", "set the brightness to {n}"]),
    (Do::BrightnessBy(10), &["brightness up"]),
    (Do::BrightnessBy(-10), &["brightness down"]),
    (Do::Lock, &["lock my|the computer|screen"]),
    (Do::Quiet(true), &["turn on do not disturb"]),
    (Do::Quiet(false), &["turn off do not disturb"]),
    (Do::Dark(true), &["turn on dark mode", "switch to dark mode"]),
    (Do::Dark(false), &["turn off dark mode", "switch to light mode"]),
    (Do::AddToNote, &["add {text} to my {note}"]),
    (Do::NewNote, &["new note called {title}"]),
    (Do::Day, &["what's on my calendar {day}", "what is on my calendar {day}"]),
    (Do::AddEvent, &["add {title} to my calendar {when}"]),
    (Do::Remind, &["remind me {when} to {text}"]),
];

/// A step's argument that the shell fills in with what the first step made (the id of the event it
/// added), for an undo that cannot be known before the act.
pub const MADE: &str = "{made}";

/// What the person's sentence comes to on this machine now.
pub fn answer(said: &str, world: &dyn World) -> Answer {
    // Quoted words are somebody's words, or the thing itself and not an order.
    if said.contains(['"', '\u{201c}', '\u{201d}']) {
        return Answer::NotMine;
    }
    let Some(words) = words::split(said) else { return Answer::NotMine };
    let now = world.now();
    let mut readings: Vec<(usize, Answer)> = Vec::new();
    for (what, patterns) in PHRASES {
        for pattern in *patterns {
            for fit in pattern::fits(pattern, &words, now) {
                let got = resolve(*what, &fit, world);
                if got != Answer::NotMine && !readings.iter().any(|(n, a)| *n == fit.named && *a == got) {
                    readings.push((fit.named, got));
                }
            }
        }
    }
    // The reading the phrase itself names most words of. Two different ones that tie: neither.
    let Some(most) = readings.iter().map(|(n, _)| *n).max() else { return Answer::NotMine };
    let mut top = readings.into_iter().filter(|(n, _)| *n == most).map(|(_, a)| a);
    match (top.next(), top.next()) {
        (Some(one), None) => one,
        _ => Answer::NotMine,
    }
}

fn step(app: &'static str, action: &'static str, args: Value) -> Step {
    Step { app, action, args }
}

fn done(steps: Vec<Step>, done: impl Into<String>, undo: Option<Step>) -> Answer {
    Answer::Do { steps, done: done.into(), undo }
}

fn resolve(what: Do, fit: &Fit, world: &dyn World) -> Answer {
    resolved(what, fit, world).unwrap_or_else(|e| e)
}

/// The one of `names` whose whole name is `said`, or one of `candidates` in turn (the first that
/// is any name at all). Two of one name: none. Never the nearest, never a part of a name.
fn whole_name(candidates: &[String], names: &[&str]) -> Option<usize> {
    for said in candidates {
        let key = words::key(said);
        if key.is_empty() {
            continue;
        }
        let hits: Vec<usize> = (0..names.len()).filter(|i| words::key(names[*i]) == key).collect();
        match hits.len() {
            0 => continue,
            1 => return Some(hits[0]),
            _ => return None,
        }
    }
    None
}

/// "shopping list" is first the title "shopping list", and only then the title "shopping".
fn with_and_without_ending(said: &str) -> Vec<String> {
    let mut out = vec![said.to_string()];
    for ending in [" list", " note"] {
        if let Some(rest) = said.to_lowercase().strip_suffix(ending).map(str::len) {
            out.push(said[..rest].to_string());
        }
    }
    out
}

fn resolved(what: Do, fit: &Fit, world: &dyn World) -> Result<Answer, Answer> {
    let not = || Answer::NotMine;
    let now = world.now();
    Ok(match what {
        Do::Open => {
            let apps = world.apps().ok_or_else(not)?;
            let names: Vec<&str> = apps.iter().map(|(_, n)| n.as_str()).collect();
            let i = whole_name(&[fit.text("app").to_string()], &names).ok_or_else(not)?;
            done(vec![step("shell", "open_app", json!({ "name": apps[i].0 }))], format!("{} is open.", apps[i].1), None)
        }
        Do::OpenNote | Do::OpenNoteLast => {
            let said = fit.text("note");
            let candidates = if what == Do::OpenNoteLast { vec![format!("{said} note"), said.to_string()] } else { vec![said.to_string()] };
            let title = note(&candidates, world)?;
            // The note, then the window: `open_note` alone can leave it loaded with nothing on screen (#1928).
            done(
                vec![step("notes", "open_note", json!({ "title": title })), step("shell", "open_app", json!({ "name": "notes" }))],
                format!("\u{201c}{title}\u{201d} is open."),
                None,
            )
        }
        Do::Volume => {
            let n = fit.number("n").ok_or_else(not)?;
            if n < 1 {
                return Err(not());
            }
            let before = world.volume();
            let undo = before.filter(|v| *v != n).map(|v| step("shell", "set_volume", json!({ "level": v })));
            done(vec![step("shell", "set_volume", json!({ "level": n }))], format!("Volume {n}."), undo)
        }
        Do::VolumeBy(by) => {
            // The level is worked out here, from what it is now, so that the undo puts back what was
            // there (95 and up is 100, and back is 95, not 90).
            let before = world.volume().ok_or_else(not)?;
            let to = (before + by).clamp(0, 100);
            let undo = (to != before).then(|| step("shell", "set_volume", json!({ "level": before })));
            done(vec![step("shell", "set_volume", json!({ "level": to }))], format!("Volume {to}."), undo)
        }
        Do::Mute(on) => {
            // Undo only when something changed: "mute" when it is muted has none.
            let undo = (world.muted() == Some(!on)).then(|| step("shell", "set_mute", json!({ "muted": !on })));
            done(vec![step("shell", "set_mute", json!({ "muted": on }))], if on { "Muted." } else { "Sound is on." }, undo)
        }
        Do::Brightness => {
            let n = fit.number("n").ok_or_else(not)?;
            // A dark screen is not a setting to say in a sentence.
            if n < MIN_BRIGHTNESS {
                return Err(not());
            }
            let undo = world.brightness().filter(|b| *b != n).map(|b| step("shell", "set_brightness", json!({ "level": b })));
            done(vec![step("shell", "set_brightness", json!({ "level": n }))], format!("Brightness {n}."), undo)
        }
        Do::BrightnessBy(by) => {
            let before = world.brightness().ok_or_else(not)?;
            let to = (before + by).clamp(MIN_BRIGHTNESS, 100);
            let undo = (to != before).then(|| step("shell", "set_brightness", json!({ "level": before })));
            done(vec![step("shell", "set_brightness", json!({ "level": to }))], format!("Brightness {to}."), undo)
        }
        Do::Lock => done(vec![step("shell", "lock", json!({}))], "Locked.", None),
        Do::Quiet(on) => {
            let undo = (world.quiet() == Some(!on)).then(|| step("shell", "set_do_not_disturb", json!({ "on": !on })));
            done(
                vec![step("shell", "set_do_not_disturb", json!({ "on": on }))],
                if on { "Nothing will disturb you." } else { "Notifications are back." },
                undo,
            )
        }
        Do::Dark(on) => {
            let undo = (world.dark() == Some(!on)).then(|| step("shell", "set_dark_style", json!({ "dark": !on })));
            done(vec![step("shell", "set_dark_style", json!({ "dark": on }))], if on { "Dark." } else { "Light." }, undo)
        }
        Do::AddToNote => {
            let text = fit.text("text");
            if !text::note_line(text) {
                return Err(not());
            }
            // "list" and "note" said after the title are first tried as part of it, exactly.
            let title = note(&with_and_without_ending(fit.text("note")), world)?;
            let line = as_next_line(&world.note_text(&title).ok_or_else(not)?, text);
            done(
                vec![
                    step("notes", "open_note", json!({ "title": title })),
                    // The title is in the append itself: a note opened in between is not written to.
                    step("notes", "append", json!({ "title": title, "text": line })),
                ],
                format!("Added \u{201c}{text}\u{201d} to \u{201c}{title}\u{201d}."),
                None,
            )
        }
        Do::NewNote => {
            let title = fit.text("title");
            if !text::note_title(title) {
                return Err(not());
            }
            // A second note of one name would make every later sentence about it a question.
            let notes = world.notes().ok_or_else(not)?;
            if notes.iter().any(|n| words::key(n) == words::key(title)) {
                return Ok(Answer::Ask(format!("There is already a note \u{201c}{title}\u{201d}. Give the new one another name.")));
            }
            done(
                vec![step("notes", "new_note", json!({ "title": title })), step("shell", "open_app", json!({ "name": "notes" }))],
                format!("\u{201c}{title}\u{201d} is ready."),
                None,
            )
        }
        Do::Day => Answer::Day(fit.day("day").ok_or_else(not)?),
        Do::AddEvent => {
            let title = fit.text("title");
            if !text::event_title(title) {
                return Err(not());
            }
            let at = fit.when("when").ok_or_else(not)?;
            let (Some(date), Some(time)) = (at.date, at.time) else { return Err(not()) };
            make_event(title, date, time, now, false)?
        }
        Do::Remind => {
            let text = fit.text("text");
            if !text::reminder(text) {
                return Err(not());
            }
            let at = fit.when("when").ok_or_else(not)?;
            let time = at.time.ok_or_else(not)?;
            make_event(text, at.date.unwrap_or(now.date()), time, now, true)?
        }
    })
}

/// The dimmest a sentence sets the screen to.
const MIN_BRIGHTNESS: i64 = 10;

/// The note whose whole title is one of `candidates`, in turn.
fn note(candidates: &[String], world: &dyn World) -> Result<String, Answer> {
    let notes = world.notes().ok_or(Answer::NotMine)?;
    let names: Vec<&str> = notes.iter().map(String::as_str).collect();
    whole_name(candidates, &names).map(|i| notes[i].clone()).ok_or(Answer::NotMine)
}

fn make_event(title: &str, date: NaiveDate, time: NaiveTime, now: NaiveDateTime, reminder: bool) -> Result<Answer, Answer> {
    if date.and_time(time) <= now {
        return Ok(Answer::Ask(format!("{} is already past. Which day did you mean?", moment(date, Some(time)))));
    }
    let mut args = json!({ "title": title, "date": date.to_string(), "time": time.format("%H:%M").to_string() });
    let what = if reminder {
        args["reminder_minutes"] = json!(0);
        "I will remind you:"
    } else {
        "In your calendar:"
    };
    // Taken back as exactly the event it made: its id is the one the calendar answers with.
    let undo = step("calendar", "delete_own_event", json!({ "id": MADE }));
    Ok(done(vec![step("calendar", "add_event", args)], format!("{what} \u{201c}{title}\u{201d}, {}.", moment(date, Some(time))), Some(undo)))
}

fn moment(date: NaiveDate, time: Option<NaiveTime>) -> String {
    let day = date.format("%A %-d %B");
    time.map_or(day.to_string(), |t| format!("{day} at {}", t.format("%H:%M")))
}

/// `text` as the next line of a note, in the way the note is written: a bullet after bullets, an open
/// box after boxes, the next number after numbers. Never a blank line between.
pub fn as_next_line(note: &str, text: &str) -> String {
    let last = note.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    let indent = &last[..last.len() - last.trim_start().len()];
    let body = last.trim_start();
    let mark = if body.starts_with("- [") || body.starts_with("* [") {
        format!("{} [ ] ", &body[..1])
    } else if body.starts_with("- ") || body.starts_with("* ") {
        body[..2].to_string()
    } else {
        match body.split_once(". ").and_then(|(n, _)| n.parse::<u32>().ok()) {
            Some(n) => format!("{}. ", n.saturating_add(1)),
            None => String::new(),
        }
    };
    let joint = if note.is_empty() || note.ends_with('\n') { "" } else { "\n" };
    let indent = if mark.is_empty() { "" } else { indent };
    format!("{joint}{indent}{mark}{text}\n")
}

/// What to say of a day, once its events are read.
pub fn day_words(date: NaiveDate, now: NaiveDateTime, events: &[Event]) -> String {
    let day = if date == now.date() {
        "Today".to_string()
    } else if Some(date) == now.date().checked_add_days(Days::new(1)) {
        "Tomorrow".to_string()
    } else {
        date.format("%A %-d %B").to_string()
    };
    let mut on: Vec<&Event> = events.iter().filter(|e| e.date == date).collect();
    on.sort_by_key(|e| e.time);
    if on.is_empty() {
        return format!("{day}: nothing in your calendar.");
    }
    let lines: Vec<String> = on
        .iter()
        .map(|e| e.time.map_or(format!("All day: {}", e.title), |t| format!("{} {}", t.format("%H:%M"), e.title)))
        .collect();
    format!("{day}:\n{}", lines.join("\n"))
}

#[cfg(test)]
mod tests;
