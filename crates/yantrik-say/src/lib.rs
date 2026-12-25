//! Everyday commands with no AI (#1931): a sentence the person typed or said becomes the exact action
//! it names, or it is not this crate's and goes to the mind as it always did.
//!
//! **Silence before a wrong act.** A sentence is taken only when every word of it is accounted for,
//! every name in it is one that exists, and one reading is left. Two things with one name are asked
//! about. Nothing is guessed, corrected or completed.
//!
//! **Fixed meanings only, and one list with Undo (#1931, round 3).** A command has one fixed meaning (a
//! level, a switch, an app or a note opened by its whole name, a day read out), or it can be taken back
//! with one press (a line added to a list). A reminder or a calendar entry said in one of a few exact shapes
//! (`remind`, #1971) is **shown first and written only when the person presses Add** (`Answer::Confirm`).
//! Anything else is for the mind: no new note, no window, no file, no move of an event.
//!
//! **Nothing that leaves the machine.** No delete, no send, no payment, no account and no power-off:
//! those stay with their own buttons and cards.
//!
//! **Only the person's own words.** The caller passes what was typed or spoken at the desktop, never a
//! message from a program, a mail or a mind; this crate cannot tell them apart.

mod pattern;
pub mod text;
pub mod failure;
pub mod capture;
pub mod clock;
pub mod confirm;
pub mod heard;
pub mod lookout;
pub mod lane;
pub mod library;
pub mod remind;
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
    /// `undo` is what puts back exactly what the steps changed, in order; none when nothing changed.
    Do { steps: Vec<Step>, done: String, undo: Vec<Step> },
    /// Read one day of the calendar and say what is on it.
    Day(NaiveDate),
    /// The sentence is understood and one thing is open: this question, and nothing is done. (Nothing
    /// asks in round 3; the shell still shows one if a later step brings it back.)
    Ask(String),
    /// A reminder or a calendar entry (#1971), shown first and written only when the person presses Add.
    /// `shown` is the line, `detail` what it will do, `steps` what is done on Add (and only then), `done` what is
    /// said after, and `undo` what takes back exactly the event that was made (by the id the calendar answered
    /// with, see [`MADE`]).
    Confirm { shown: String, detail: String, steps: Vec<Step>, done: String, undo: Vec<Step> },
    /// A reading from this computer, said at once (#1987): nothing is changed, so there is no Undo. The text
    /// says where it is from.
    Tell(String),
    /// For the mind.
    NotMine,
}

/// How a wall-clock time stands in the machine's zone on its day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// It happens once.
    One,
    /// It happens twice (the clocks go back): which one is meant is not known.
    Twice,
    /// It never happens (the clocks go forward).
    Never,
}

/// An event as the calendar holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub date: NaiveDate,
    /// `None` for one that lasts all day.
    pub time: Option<NaiveTime>,
    /// Whether it repeats, or other people are in it.
    pub shared_or_repeats: bool,
}

/// The machine as it is now. Each list is asked for only when a sentence needs it.
///
/// **A list is whole or it is `None`.** One that was cut short, or that holds something that could not
/// be read, is `None`: the only "Dentist" in half a calendar may be the wrong one, and "nothing on
/// Monday" from a list with an entry dropped is untrue (both seen on VM 541, 24 December).
pub trait World {
    fn now(&self) -> NaiveDateTime;
    /// How `at` stands in the machine's zone. A zone with no change in it (the default) has each time once.
    fn zone(&self, _at: NaiveDateTime) -> Zone {
        Zone::One
    }
    /// The wall-clock time `minutes` real minutes after `from`, across a change of the clocks.
    fn after(&self, from: NaiveDateTime, minutes: i64) -> Option<NaiveDateTime> {
        from.checked_add_signed(chrono::Duration::minutes(minutes))
    }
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
    /// Whether the last line of this conversation was a volume line of this lane ("turn it up" is only that).
    fn volume_line_before(&self) -> bool {
        false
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
    /// "add <item> to my <title> [list]": one line on a list, taken back with one press.
    AddToList,
    Day,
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
    (Do::AddToList, &["add {text} to my {note}"]),
    (Do::Day, &["what's on my calendar {day}", "what is on my calendar {day}"]),
];

/// The one argument of an undo step that the shell fills in with what the first step answered with (the
/// take-back Notes made for the line it added, which only Notes can make), for an undo that cannot be
/// known before the act. The step's arguments are `{"from": "{made}"}` until then.
pub const MADE: &str = "{made}";

/// What the person's sentence comes to on this machine now.
pub fn answer(said: &str, world: &dyn World) -> Answer {
    // Quoted words are somebody's words, or the thing itself and not an order.
    if said.contains(['"', '\u{201c}', '\u{201d}']) {
        return Answer::NotMine;
    }
    let Some(words) = words::split(said) else { return Answer::NotMine };
    if let Some(offer) = remind::read(&words, world) {
        return offer;
    }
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

fn done(steps: Vec<Step>, done: impl Into<String>, undo: Vec<Step>) -> Answer {
    Answer::Do { steps, done: done.into(), undo }
}

fn resolve(what: Do, fit: &Fit, world: &dyn World) -> Answer {
    resolved(what, fit, world).unwrap_or_else(|e| e)
}

/// What the person said after the title, which a title is first tried with, exactly.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Nothing: the title is all they said.
    None,
    /// "list" said after the title, which is not part of it.
    List,
    /// "note" said after the title, which is not part of it.
    Note,
}

/// The note whose whole title, **marks and all** ("C++" is not "C#", "Trip!" is not "Trip"), is what the
/// person said, tried first as said and then without a "list" or "note" at the end. Two notes of one
/// title: none. `ok` says whether the person's words allow that title with that ending.
fn exact_title(said: &str, notes: &[String], ok: impl Fn(&str, Ending) -> bool) -> Option<String> {
    let mut candidates = vec![(said.to_string(), Ending::None)];
    let low = said.to_lowercase();
    for (word, ending) in [(" list", Ending::List), (" note", Ending::Note)] {
        if let Some(n) = low.strip_suffix(word).map(str::len) {
            candidates.push((said[..n].to_string(), ending));
        }
    }
    for (candidate, ending) in candidates {
        let key = words::exact(&candidate);
        if key.is_empty() {
            continue;
        }
        let hits: Vec<&String> = notes.iter().filter(|t| words::exact(t) == key).collect();
        match hits.len() {
            0 => continue,
            1 => return ok(hits[0], ending).then(|| hits[0].clone()),
            _ => return None,
        }
    }
    None
}

/// Whether `title` has the word "list" in it.
fn is_a_list(title: &str) -> bool {
    words::key(title).split(' ').any(|w| w == "list")
}

fn resolved(what: Do, fit: &Fit, world: &dyn World) -> Result<Answer, Answer> {
    let not = || Answer::NotMine;
    Ok(match what {
        Do::Open => {
            let apps = world.apps().ok_or_else(not)?;
            let names: Vec<&str> = apps.iter().map(|(_, n)| n.as_str()).collect();
            // The app's whole name, as it is written: "/notes" and "-notes-" are not "Notes".
            let said = fit.text("app");
            let hits: Vec<usize> = (0..names.len()).filter(|i| words::exact(names[*i]) == words::exact(said)).collect();
            let [i] = hits[..] else { return Err(not()) };
            done(vec![step("shell", "open_app", json!({ "name": apps[i].0 }))], format!("{} is open.", apps[i].1), vec![])
        }
        Do::OpenNote | Do::OpenNoteLast => {
            let said = fit.text("note");
            let notes = world.notes().ok_or_else(not)?;
            // "open the trip note": `note` is first tried as part of the title, exactly, then without.
            let title = if what == Do::OpenNoteLast {
                exact_title(&format!("{said} note"), &notes, |_, _| true)
            } else {
                exact_title(said, &notes, |_, e| e == Ending::None)
            }
            .ok_or_else(not)?;
            // The note, then the window: `open_note` alone can leave it loaded with nothing on screen (#1928).
            done(
                vec![step("notes", "open_note", json!({ "title": title })), step("shell", "open_app", json!({ "name": "notes" }))],
                format!("\u{201c}{title}\u{201d} is open."),
                vec![],
            )
        }
        Do::Volume => {
            let n = fit.number("n").ok_or_else(not)?;
            // A level so low is "volume 2" of a book as often as a setting; it is not one to say in a sentence.
            if n < MIN_VOLUME {
                return Err(not());
            }
            let before = world.volume();
            let undo = before.filter(|v| *v != n).map(|v| step("shell", "set_volume", json!({ "level": v }))).into_iter().collect();
            done(vec![step("shell", "set_volume", json!({ "level": n }))], format!("Volume {n}."), undo)
        }
        Do::VolumeBy(by) => {
            // The level is worked out here, from what it is now, so that the undo puts back what was
            // there (95 and up is 100, and back is 95, not 90).
            let before = world.volume().ok_or_else(not)?;
            let to = (before + by).clamp(0, 100);
            let mut steps = Vec::new();
            let mut undo = Vec::new();
            // "Volume up" while muted unmutes, as the volume key does: hearing nothing is not an answer.
            if by > 0 && world.muted() == Some(true) {
                steps.push(step("shell", "set_mute", json!({ "muted": false })));
                undo.push(step("shell", "set_mute", json!({ "muted": true })));
            }
            steps.push(step("shell", "set_volume", json!({ "level": to })));
            if to != before {
                undo.push(step("shell", "set_volume", json!({ "level": before })));
            }
            done(steps, format!("Volume {to}."), undo)
        }
        Do::Mute(on) => {
            // Undo only when something changed: "mute" when it is muted has none.
            let undo = (world.muted() == Some(!on)).then(|| step("shell", "set_mute", json!({ "muted": !on }))).into_iter().collect();
            done(vec![step("shell", "set_mute", json!({ "muted": on }))], if on { "Muted." } else { "Sound is on." }, undo)
        }
        Do::Brightness => {
            let n = fit.number("n").ok_or_else(not)?;
            // A dark screen is not a setting to say in a sentence.
            if n <= MIN_BRIGHTNESS {
                return Err(not());
            }
            let undo = world.brightness().filter(|b| *b != n).map(|b| step("shell", "set_brightness", json!({ "level": b }))).into_iter().collect();
            done(vec![step("shell", "set_brightness", json!({ "level": n }))], format!("Brightness {n}."), undo)
        }
        Do::BrightnessBy(by) => {
            let before = world.brightness().ok_or_else(not)?;
            let to = (before + by).clamp(MIN_BRIGHTNESS, 100);
            let undo = (to != before).then(|| step("shell", "set_brightness", json!({ "level": before }))).into_iter().collect();
            done(vec![step("shell", "set_brightness", json!({ "level": to }))], format!("Brightness {to}."), undo)
        }
        Do::Lock => done(vec![step("shell", "lock", json!({}))], "Locked.", vec![]),
        Do::Quiet(on) => {
            let undo = (world.quiet() == Some(!on)).then(|| step("shell", "set_do_not_disturb", json!({ "on": !on }))).into_iter().collect();
            done(
                vec![step("shell", "set_do_not_disturb", json!({ "on": on }))],
                if on { "Nothing will disturb you." } else { "Notifications are back." },
                undo,
            )
        }
        Do::Dark(on) => {
            let undo = (world.dark() == Some(!on)).then(|| step("shell", "set_dark_style", json!({ "dark": !on }))).into_iter().collect();
            done(vec![step("shell", "set_dark_style", json!({ "dark": on }))], if on { "Dark." } else { "Light." }, undo)
        }
        Do::AddToList => {
            let text = fit.text("text");
            if !text::list_item(text) {
                return Err(not());
            }
            // A list: its title has the word "list" in it, or the person said "list" after its exact title.
            let notes = world.notes().ok_or_else(not)?;
            let title = exact_title(fit.text("note"), &notes, |title, ending| match ending {
                Ending::List => true,
                Ending::None | Ending::Note => is_a_list(title),
            })
            .ok_or_else(not)?;
            let line = as_next_line(&world.note_text(&title).ok_or_else(not)?, text);
            done(
                vec![
                    step("notes", "open_note", json!({ "title": title })),
                    // The title is in the append itself: a note opened in between is not written to.
                    step("notes", "append", json!({ "title": title, "text": line })),
                ],
                format!("Added \u{201c}{text}\u{201d} to \u{201c}{title}\u{201d}."),
                // Exactly that line, if it is still the last one and the note is unchanged: Notes' own
                // answer to the append is the key, so the shell fills it in once the append has settled.
                vec![step("notes", "take_back_line", json!({ "from": MADE }))],
            )
        }
        Do::Day => Answer::Day(fit.day("day").ok_or_else(not)?),
    })
}

/// The dimmest a sentence sets the screen to, by a step; a number said is more than this.
const MIN_BRIGHTNESS: i64 = 10;

/// The lowest level a number said sets the volume to.
const MIN_VOLUME: i64 = 5;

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
