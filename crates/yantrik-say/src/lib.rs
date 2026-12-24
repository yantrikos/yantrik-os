//! Everyday commands with no AI (#1931): a sentence the person typed or said becomes the exact action
//! it names, or it is not this crate's and goes to the mind as it always did.
//!
//! **Silence before a wrong act.** A sentence is taken only when every word of it is accounted for,
//! every name in it is one that exists, and one reading is left. Two things with one name are asked
//! about. Nothing is guessed, corrected or completed.
//!
//! **Only what the person can undo, and nothing that leaves the machine.** No delete, no send, no
//! payment, no account and no power-off: those stay with their own buttons and cards.
//!
//! **Only the person's own words.** The caller passes what was typed or spoken at the desktop, never a
//! message from a program, a mail or a mind; this crate cannot tell them apart.

mod pattern;
pub mod lane;
pub mod library;
pub mod when;
pub mod words;

pub use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime};
use pattern::Fit;
use serde_json::{json, Value};
use words::Pick;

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
    /// Titles of the open windows.
    fn windows(&self) -> Option<Vec<String>>;
    /// Titles of the notes, Trash left out.
    fn notes(&self) -> Option<Vec<String>>;
    /// The text of one note.
    fn note_text(&self, title: &str) -> Option<String>;
    /// Events from today on.
    fn events(&self) -> Option<Vec<Event>>;
    /// The output volume now, 0 to 100.
    fn volume(&self) -> Option<i64>;
    /// Whether a sentence that moves an event is this crate's. Off unless the shell turns it on: the
    /// move is the next step's (#1931), with a way of its own through the Calendar, and until then
    /// "move my dentist to Friday" goes to the mind untouched.
    fn may_move_events(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Open,
    OpenNote,
    Close,
    Focus,
    Minimise,
    Maximise,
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
    MoveEvent,
    Remind,
    Find,
    NewFolder,
}

/// How each is said. The first line of each is the plainest.
const PHRASES: &[(Do, &[&str])] = &[
    (Do::Open, &["open|launch|start [the|my] {app}", "open|launch|start [the|my] {app} app"]),
    (Do::OpenNote, &["open|show [the|my] {note} note|list", "open|show [the|my] note|list [called|about] {note}"]),
    (Do::Close, &["close [the|my] {window}", "close [the|my] {window} window"]),
    (Do::Focus, &["go|switch to [the|my] {window}", "go|switch to [the|my] {window} window"]),
    (Do::Minimise, &["minimise|minimize|hide [the|my] {window}", "minimise|minimize|hide [the|my] {window} window"]),
    (Do::Maximise, &["maximise|maximize [the|my] {window}", "maximise|maximize [the|my] {window} window"]),
    (Do::Volume, &["[set|turn] [the] volume [to|at] {n}", "[set|turn] [the] volume up|down to {n}", "turn up|down the volume to {n}"]),
    (Do::VolumeBy(10), &["[turn] [the] volume up", "turn up the volume", "turn it up", "louder"]),
    (Do::VolumeBy(-10), &["[turn] [the] volume down", "turn down the volume", "turn it down", "quieter"]),
    (Do::Mute(true), &["mute", "mute the sound|speaker|speakers|volume", "sound off", "turn the sound off", "turn off the sound"]),
    (Do::Mute(false), &["unmute", "unmute the sound|speaker|speakers|volume", "sound on", "turn the sound on", "turn on the sound"]),
    (Do::Brightness, &["[set|turn] [the] [screen] brightness [to|at] {n}"]),
    (Do::BrightnessBy(10), &["[turn] [the] [screen] brightness up", "turn up the brightness", "brighter"]),
    (Do::BrightnessBy(-10), &["[turn] [the] [screen] brightness down", "turn down the brightness", "dimmer"]),
    (Do::Lock, &["lock", "lock the|my|this screen|computer|desktop"]),
    (Do::Quiet(true), &["do not disturb", "do not disturb on", "turn on do not disturb", "turn do not disturb on"]),
    (Do::Quiet(false), &["do not disturb off", "turn off do not disturb", "turn do not disturb off"]),
    (Do::Dark(true), &["dark mode", "dark mode on", "turn on dark mode", "switch to dark mode", "go dark"]),
    (Do::Dark(false), &["light mode", "light mode on", "turn on light mode", "switch to light mode", "turn off dark mode", "dark mode off"]),
    (Do::AddToNote, &["add|put {text} to|on|in [my|the] {note} list|note", "add|put {text} to|on|in [my|the] note|list called {note}"]),
    (Do::NewNote, &["new note {title}", "new note called|titled {title}", "make|create|start a [new] note called|titled {title}"]),
    (Do::Day, &["what's on [my calendar] {when}", "what's on {when}", "what is on {when}", "what do i have {when}", "show [me] [my] {when}", "my day {when}"]),
    (Do::AddEvent, &["add|put|schedule {title} {when}", "add|put|schedule {title} to|on|in my|the calendar {when}"]),
    (Do::MoveEvent, &["move|reschedule [my|the] {event} to {when}"]),
    (Do::Remind, &["remind me to {text} {when}", "remind me {when} to {text}"]),
    (Do::Find, &["find [the|my] file|files [called|named|about] {words}"]),
    (Do::NewFolder, &["new folder {title}", "new folder called|named {title}", "make|create a [new] folder called|named {title}"]),
];

/// What the person's sentence comes to on this machine now.
pub fn answer(said: &str, world: &dyn World) -> Answer {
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

/// One of `names`, or what to answer instead.
fn one_of(said: &str, names: &[&str], kind: &str) -> Result<usize, Answer> {
    match words::pick(said, names) {
        Pick::One(i) => Ok(i),
        Pick::None => Err(Answer::NotMine),
        Pick::Several(hits) => {
            let shown: Vec<String> = hits.iter().take(4).map(|i| format!("\u{201c}{}\u{201d}", names[*i])).collect();
            let more = if hits.len() > 4 { format!(" and {} more", hits.len() - 4) } else { String::new() };
            Err(Answer::Ask(format!("Which {kind}? I found {}{more}. Say its whole name.", shown.join(", "))))
        }
    }
}

fn resolve(what: Do, fit: &Fit, world: &dyn World) -> Answer {
    resolved(what, fit, world).unwrap_or_else(|e| e)
}

fn resolved(what: Do, fit: &Fit, world: &dyn World) -> Result<Answer, Answer> {
    let not = || Answer::NotMine;
    let now = world.now();
    Ok(match what {
        Do::Open => {
            let apps = world.apps().ok_or_else(not)?;
            let names: Vec<&str> = apps.iter().map(|(_, n)| n.as_str()).collect();
            let i = one_of(fit.text("app"), &names, "app")?;
            done(vec![step("shell", "open_app", json!({ "name": apps[i].0 }))], format!("{} is open.", apps[i].1), None)
        }
        Do::OpenNote => {
            let title = note(fit, world)?;
            // The note, then the window: `open_note` alone can leave it loaded with nothing on screen (#1928).
            done(
                vec![step("notes", "open_note", json!({ "title": title })), step("shell", "open_app", json!({ "name": "notes" }))],
                format!("\u{201c}{title}\u{201d} is open."),
                None,
            )
        }
        Do::Close | Do::Focus | Do::Minimise | Do::Maximise => {
            let windows = world.windows().ok_or_else(not)?;
            let names: Vec<&str> = windows.iter().map(String::as_str).collect();
            let title = names[one_of(fit.text("window"), &names, "window")?];
            let (action, said) = match what {
                Do::Close => ("close_window", "is closed"),
                Do::Focus => ("focus_window", "is in front"),
                Do::Minimise => ("minimise_window", "is out of the way"),
                _ => ("maximise_window", "fills the screen"),
            };
            done(vec![step("shell", action, json!({ "title": title }))], format!("{title} {said}."), None)
        }
        Do::Volume => {
            let n = fit.number("n").ok_or_else(not)?;
            let back = world.volume().map(|v| step("shell", "set_volume", json!({ "level": v })));
            done(vec![step("shell", "set_volume", json!({ "level": n }))], format!("Volume {n}."), back)
        }
        Do::VolumeBy(by) => {
            let back = world.volume().map(|v| step("shell", "set_volume", json!({ "level": v })));
            done(vec![step("shell", "set_volume", json!({ "step": by }))], if by > 0 { "Louder." } else { "Quieter." }, back)
        }
        Do::Mute(on) => done(
            vec![step("shell", "set_mute", json!({ "muted": on }))],
            if on { "Muted." } else { "Sound is on." },
            Some(step("shell", "set_mute", json!({ "muted": !on }))),
        ),
        Do::Brightness => {
            let n = fit.number("n").ok_or_else(not)?;
            done(vec![step("shell", "set_brightness", json!({ "level": n }))], format!("Brightness {n}."), None)
        }
        Do::BrightnessBy(by) => done(
            vec![step("shell", "set_brightness", json!({ "step": by }))],
            if by > 0 { "Brighter." } else { "Dimmer." },
            Some(step("shell", "set_brightness", json!({ "step": -by }))),
        ),
        Do::Lock => done(vec![step("shell", "lock", json!({}))], "Locked.", None),
        Do::Quiet(on) => done(
            vec![step("shell", "set_do_not_disturb", json!({ "on": on }))],
            if on { "Nothing will disturb you." } else { "Notifications are back." },
            Some(step("shell", "set_do_not_disturb", json!({ "on": !on }))),
        ),
        Do::Dark(on) => done(
            vec![step("shell", "set_dark_style", json!({ "dark": on }))],
            if on { "Dark." } else { "Light." },
            Some(step("shell", "set_dark_style", json!({ "dark": !on }))),
        ),
        Do::AddToNote => {
            let title = note(fit, world)?;
            let text = fit.text("text");
            let line = as_next_line(&world.note_text(&title).ok_or_else(not)?, text);
            done(
                vec![step("notes", "open_note", json!({ "title": title })), step("notes", "append", json!({ "text": line }))],
                format!("Added \u{201c}{text}\u{201d} to \u{201c}{title}\u{201d}."),
                None,
            )
        }
        Do::NewNote => {
            let title = fit.text("title");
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
        Do::Day => match fit.when("when").ok_or_else(not)? {
            when::When { date: Some(date), time: None } => Answer::Day(date),
            _ => return Err(not()),
        },
        Do::AddEvent => {
            let title = fit.text("title");
            let at = fit.when("when").ok_or_else(not)?;
            let (Some(date), Some(time)) = (at.date, at.time) else { return Err(not()) };
            make_event(title, date, time, now, None)?
        }
        Do::Remind => {
            let at = fit.when("when").ok_or_else(not)?;
            let time = at.time.ok_or_else(not)?;
            make_event(fit.text("text"), at.date.unwrap_or(now.date()), time, now, Some(0))?
        }
        Do::MoveEvent => {
            if !world.may_move_events() {
                return Err(not());
            }
            let events = world.events().ok_or_else(not)?;
            let names: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
            let i = match words::pick(fit.text("event"), &names) {
                Pick::One(i) => i,
                Pick::None => return Err(not()),
                Pick::Several(hits) => {
                    let shown: Vec<String> = hits.iter().take(4).map(|i| format!("\u{201c}{}\u{201d} on {}", events[*i].title, moment(events[*i].date, events[*i].time))).collect();
                    return Ok(Answer::Ask(format!("Which one? I found {}. Open the calendar to move the one you mean.", shown.join(", "))));
                }
            };
            let e = &events[i];
            if e.shared_or_repeats {
                return Err(not());
            }
            let at = fit.when("when").ok_or_else(not)?;
            let date = at.date.unwrap_or(e.date);
            // An all-day event given an hour is another kind of event: not a move.
            let time = match (at.time, e.time) {
                (Some(_), None) => return Err(not()),
                (said, had) => said.or(had),
            };
            if (date, time) == (e.date, e.time) {
                return Ok(Answer::Ask(format!("\u{201c}{}\u{201d} is already on {}.", e.title, moment(date, time))));
            }
            if time.is_some_and(|t| date.and_time(t) <= now) {
                return Ok(Answer::Ask(format!("{} is already past. Which day did you mean?", moment(date, time))));
            }
            let args = |date: NaiveDate, time: Option<NaiveTime>| {
                let mut a = json!({ "id": e.id, "date": date.to_string() });
                if let Some(t) = time {
                    a["time"] = json!(t.format("%H:%M").to_string());
                }
                a
            };
            done(
                vec![step("calendar", "update_event", args(date, time))],
                format!("\u{201c}{}\u{201d} is on {}.", e.title, moment(date, time)),
                Some(step("calendar", "update_event", args(e.date, e.time))),
            )
        }
        Do::Find => {
            let words = fit.text("words");
            done(vec![step("shell", "files_find", json!({ "words": words }))], format!("Files named \u{201c}{words}\u{201d}:"), None)
        }
        Do::NewFolder => {
            let title = fit.text("title");
            if title.contains(['/', '\\']) || title.starts_with(['.', '~']) {
                return Err(not());
            }
            done(vec![step("shell", "files_new_folder", json!({ "name": format!("~/{title}") }))], format!("The folder \u{201c}{title}\u{201d} is in your home."), None)
        }
    })
}

fn note(fit: &Fit, world: &dyn World) -> Result<String, Answer> {
    let notes = world.notes().ok_or(Answer::NotMine)?;
    let names: Vec<&str> = notes.iter().map(String::as_str).collect();
    // "my shopping list" is the note "Shopping list" before it is the only one with "shopping" in it.
    let said = fit.text("note");
    for ending in ["list", "note"] {
        if let Pick::One(i) = words::pick(&format!("{said} {ending}"), &names) {
            return Ok(notes[i].clone());
        }
    }
    Ok(notes[one_of(said, &names, "note")?].clone())
}

fn make_event(title: &str, date: NaiveDate, time: NaiveTime, now: NaiveDateTime, remind: Option<i64>) -> Result<Answer, Answer> {
    // "water the plants tomorrow" and "at 8" is one moment cut in two; the other reading has it whole.
    let words: Vec<String> = title.split(' ').map(str::to_lowercase).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if (1..=words.len().min(4)).any(|n| when::read(&words[words.len() - n..], now).is_some()) {
        return Err(Answer::NotMine);
    }
    if date.and_time(time) <= now {
        return Ok(Answer::Ask(format!("{} is already past. Which day did you mean?", moment(date, Some(time)))));
    }
    let mut args = json!({ "title": title, "date": date.to_string(), "time": time.format("%H:%M").to_string() });
    let what = if let Some(minutes) = remind {
        args["reminder_minutes"] = json!(minutes);
        "I will remind you:"
    } else {
        "In your calendar:"
    };
    Ok(done(vec![step("calendar", "add_event", args)], format!("{what} \u{201c}{title}\u{201d}, {}.", moment(date, Some(time))), None))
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
