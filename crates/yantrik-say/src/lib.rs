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

mod ask;
mod pattern;
pub mod sum;
pub mod text;
pub mod failure;
pub mod capture;
pub mod budget;
pub mod clock;
pub mod confirm;
pub mod heard;
pub mod folder;
pub mod jot;
pub mod trip;
pub mod lookout;
pub mod no_mind;
pub mod offers;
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
    /// The last day it is on (the day it starts for one that fits in a day). An event is on every day from `date` to here.
    pub until: NaiveDate,
    /// When a timed event ends: the moment, not a day. `None` for one that lasts all day.
    pub end: Option<NaiveDateTime>,
    /// Whether it repeats, or other people are in it.
    pub shared_or_repeats: bool,
}

impl Event {
    /// An event of one day: from `time` on that day (all day if `None`), nothing more known.
    pub fn new(id: &str, title: &str, date: NaiveDate, time: Option<NaiveTime>) -> Event {
        Event { id: id.into(), title: title.into(), date, time, until: date, end: None, shared_or_repeats: false }
    }

    /// The same event, lasting to `until` (to `end` if it is a timed one).
    pub fn lasting(mut self, until: NaiveDate, end: Option<NaiveDateTime>) -> Event {
        self.until = until;
        self.end = end;
        self
    }

    /// Whether it is on `day`: any day from its first to its last.
    pub fn is_on(&self, day: NaiveDate) -> bool {
        self.date <= day && day <= self.until
    }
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
    /// Events from today on, **only if they are at hand now**: the calendar service is up and answers without being
    /// started. For a check that must not wait for it ("mute" is not held up by a calendar). The default is none at
    /// hand: a world that holds its events already says so.
    fn events_at_hand(&self) -> Option<Vec<Event>> {
        None
    }
    /// Whether [`World::events`] is the whole calendar: nothing in it that could not be read, and no event that repeats
    /// (the service lists a repeating event once, where it began). Only then is a day with nothing on it said to be
    /// free. The default is no: silence.
    fn calendar_whole(&self) -> bool {
        false
    }
    /// Whether, where a Google account is set up, the days `from..=to` were pulled into the store in the last 30 minutes
    /// (Google's events reach the store only when a calendar tool pulls them, a window at a time). Without an account there is
    /// nothing to pull and this is yes. "Yes", "nothing" and "next" are said only of days that were read; a "No" needs nothing more.
    fn days_pulled(&self, _from: NaiveDate, _to: NaiveDate) -> bool {
        true
    }
    /// Whether a mind has spoken in this conversation. "what's next" is a step of the mind's list there, and only
    /// without one the calendar's. The default is yes: silence.
    fn mind_has_spoken(&self) -> bool {
        true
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
    /// The names of the person's own folders at the top of their home, hidden ones left out: whole or `None`. Files is
    /// opened at one of these by its exact name (#1989), and never at another.
    fn folders(&self) -> Option<Vec<String>> {
        None
    }
    /// Whether a mind is set up and can think on this machine. The default is yes: silence, so that a sentence that is not
    /// plain is never answered as if there were none.
    fn a_mind_can_think(&self) -> bool {
        true
    }
    /// Whether Resident may be shown the person's day right now: switched on in Settings, and neither Private mode nor the lock
    /// is on (#1985). The default is no: silence, so that a trip is the mind's wherever nothing says otherwise.
    fn resident_on(&self) -> bool {
        false
    }
    /// The calendar as a trip is looked for in it: 60 days back to 400 ahead, whole or `None`. Read only for a sentence that is
    /// nothing but a trip said ([`yantrik_trip::phrase_name`]) and only where [`World::resident_on`].
    fn trip_events(&self) -> Option<Vec<yantrik_trip::Event>> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Open,
    /// "open the <app>", for the apps of [`THE_APPS`] only.
    OpenThe,
    /// "open the note <title>": the words after `note` are the title.
    OpenNote,
    /// "open the <title> note": `note` said by the person is first tried as part of the title.
    OpenNoteLast,
    Volume,
    VolumeBy(i64),
    /// "turn it up": only right after a volume line.
    VolumeIt(i64),
    /// "turn the sound down to 25": a level and a direction. When the two do not agree it is the mind's.
    VolumeTo(i64),
    VolumeMax,
    Mute(bool),
    Brightness,
    BrightnessBy(i64),
    BrightnessTo(i64),
    /// Every window away. A mind may not do this (#1033); the person's own words may.
    Desktop,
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

/// The same acts, said the way people say them (#1987). Each is a sentence that could also be the title of a note or
/// of an event: then the person may mean that, and the sentence is the mind's (see [`clash`]). One meaning is left
/// and Undo puts it back, or nothing is changed.
const MORE: &[(Do, &[&str])] = &[
    (Do::Volume, &["volume to {n}", "set volume to {n}", "turn the volume to {n}", "set|turn the sound to {n}"]),
    (Do::VolumeBy(10), &["turn up the volume", "louder", "raise the volume", "turn the sound up", "turn up the sound"]),
    (Do::VolumeBy(-10), &["turn down the volume", "quieter", "lower the volume", "turn the sound down", "turn down the sound"]),
    (Do::VolumeTo(1), &["turn the volume|sound up to {n}", "turn up the volume|sound to {n}", "raise the volume to {n}", "volume up to {n}"]),
    (Do::VolumeTo(-1), &["turn the volume|sound down to {n}", "turn down the volume|sound to {n}", "lower the volume to {n}", "volume down to {n}"]),
    (Do::VolumeIt(10), &["turn it up"]),
    (Do::VolumeIt(-10), &["turn it down"]),
    (Do::VolumeMax, &["max volume"]),
    (Do::Mute(true), &["mute", "mute sound"]),
    (Do::Mute(false), &["unmute"]),
    (Do::Brightness, &["brightness to {n}", "set brightness to {n}"]),
    (Do::BrightnessBy(10), &["turn up the brightness", "make the screen brighter"]),
    (Do::BrightnessBy(-10), &["turn down the brightness", "make the screen darker", "dim the screen"]),
    (Do::BrightnessTo(1), &["turn the brightness up to {n}", "turn up the brightness to {n}"]),
    (Do::BrightnessTo(-1), &["turn the brightness down to {n}", "turn down the brightness to {n}", "dim the screen to {n}"]),
    (Do::Desktop, &["show the desktop", "show desktop", "show me the desktop", "minimize|minimise all windows"]),
    (Do::Lock, &["lock", "lock screen"]),
    (Do::Quiet(true), &["do not disturb", "do not disturb on", "dnd on", "enable do not disturb", "enable dnd"]),
    (Do::Quiet(false), &["do not disturb off", "dnd off", "disable do not disturb", "disable dnd"]),
    (Do::Dark(true), &["dark mode", "dark mode on", "enable dark mode"]),
    (Do::Dark(false), &["light mode", "dark mode off", "disable dark mode"]),
];

/// Opening an app said the other ways people say it (#1987): still only an app's whole name that exists.
const OPENS: &[(Do, &[&str])] = &[
    (Do::Open, &["open my {app}", "open the {app} app", "open {app} app", "launch|start|show {app}", "show me my {app}"]),
    (Do::OpenThe, &["open the {app}"]),
];

/// The apps "open the {app}" opens (#2083), by app id. Their name is no word for what is in them: "the terminal" is
/// the program and never a note's or an event's title, as "the notes", "the calendar", "the files" and "the music"
/// may be, and those stay with the mind.
const THE_APPS: &[&str] = &["terminal", "browser", "calculator", "editor", "settings"];

/// Whether the whole sentence is also the title of a note or of an event ("dark mode" is a note's name as well): then
/// it is for the mind. Not known, because a list could not be read whole, is the same.
fn clash(words: &[words::Word], world: &dyn World) -> bool {
    let said = words::key(&words.iter().map(|w| w.low.as_str()).collect::<Vec<_>>().join(" "));
    // What is at hand: the notes' own files, and the events only if the calendar service answers without being started. A sentence
    // such as "mute" does not wait for a service to start.
    let Some(notes) = world.notes() else { return true };
    notes.iter().any(|t| words::key(t) == said) || world.events_at_hand().is_some_and(|events| events.iter().any(|e| words::key(&e.title) == said))
}

/// Whether what the calendar lists for `from..=to` is all there is: nothing in the store that could not be read, no event that
/// repeats, and, with a Google account, those days pulled lately. "Yes", "nothing" and "next" are said of this only.
pub(crate) fn whole_over(world: &dyn World, from: NaiveDate, to: NaiveDate) -> bool {
    whole_state(world, from, to) == Whole::Yes
}

/// [`whole_over`], and why not: what could not be read is said first, then Google days that were not asked lately.
pub(crate) fn whole_state(world: &dyn World, from: NaiveDate, to: NaiveDate) -> Whole {
    if !world.calendar_whole() {
        Whole::Unread
    } else if !world.days_pulled(from, to) {
        Whole::NotChecked
    } else {
        Whole::Yes
    }
}

/// Every way a sentence may be said, for the shell's quick look at whether a sentence has the shape of any command.
pub(crate) fn every_pattern() -> impl Iterator<Item = &'static str> {
    let say = PHRASES.iter().chain(MORE).chain(OPENS).flat_map(|(_, p)| p.iter().copied());
    say.chain(ask::ASKS.iter().flat_map(|(_, p)| p.iter().copied()))
}

/// The one argument of an undo step that the shell fills in with what the first step answered with (the
/// take-back Notes made for the line it added, which only Notes can make), for an undo that cannot be
/// known before the act. The step's arguments are `{"from": "{made}"}` until then.
pub const MADE: &str = "{made}";

/// What the person's sentence comes to on this machine now.
pub fn answer(said: &str, world: &dyn World) -> Answer {
    answer_with(said, world, true)
}

/// [`answer`], with or without the forms added by #1987 (`more`): the ones said the way people say them, and the
/// questions answered at once. Typed words have them; words spoken to the machine keep what they had, so that a
/// word the engine may have heard wrong is never a bare `mute` or `lock`.
pub fn answer_with(said: &str, world: &dyn World, more: bool) -> Answer {
    // Quoted words are somebody's words, or the thing itself and not an order.
    if said.contains(['"', '\u{201c}', '\u{201d}']) {
        return Answer::NotMine;
    }
    let Some(words) = words::split(said) else { return Answer::NotMine };
    if let Some(offer) = remind::read(&words, world) {
        return offer;
    }
    // A note made, and Files shown at a folder (#1989): typed words only, as the other new forms.
    if more {
        if let Some(got) = jot::read(&words, world).or_else(|| folder::read(&words, world)) {
            return got;
        }
    }
    // A question may end in a question mark; an order may not ("lock my computer?" is no order), so only the questions look past it.
    let asked = words::without_question(&words).unwrap_or_else(|| words.clone());
    let now = world.now();
    let mut readings: Vec<(usize, Answer)> = Vec::new();
    let mut clashes: Option<bool> = None;
    for (table, new, guard) in [(PHRASES, false, false), (MORE, true, true), (OPENS, true, true)] {
        if new && !more {
            continue;
        }
        for (what, patterns) in table {
            let heard = if *what == Do::Day { &asked } else { &words };
            for pattern in *patterns {
                for fit in pattern::fits(pattern, heard, now) {
                    if guard && *clashes.get_or_insert_with(|| clash(&words, world)) {
                        return Answer::NotMine;
                    }
                    let got = resolve(*what, &fit, world);
                    if got != Answer::NotMine && !readings.iter().any(|(n, a)| *n == fit.named && *a == got) {
                        readings.push((fit.named, got));
                    }
                }
            }
        }
    }
    // What is asked and answered at once (#1987), from this computer.
    let asks: &[(ask::Ask, &[&str])] = if more { ask::ASKS } else { &[] };
    let mut clashes: Option<bool> = None;
    let said_as_typed = asked.iter().map(|w| w.raw.as_str()).collect::<Vec<_>>().join(" ");
    for (what, patterns) in asks {
        // "What's next?" is as often said to a mind, about what it just told. A title can end in the mark itself ("Dentist?"), so an
        // event is looked for by both; two that fit are two readings.
        let heard: &[&[words::Word]] = match what {
            ask::Ask::Next => &[&words],
            ask::Ask::When if asked.len() != words.len() || asked.last() != words.last() => &[&words, &asked],
            _ => &[&asked],
        };
        for pattern in *patterns {
            for fit in heard.iter().flat_map(|w| pattern::fits(pattern, w, now)) {
                // A note or an event of the same name as the sentence is asked about, not answered over (a title is looked up whole).
                // A sum is not checked at all: "2 + 2" is not a title worth waiting for.
                if *what != ask::Ask::When && !what.is_sum() && *clashes.get_or_insert_with(|| clash(&words, world)) {
                    return Answer::NotMine;
                }
                let got = ask::resolve(*what, &fit, &said_as_typed, world);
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
        Do::Open | Do::OpenThe => {
            let apps = world.apps().ok_or_else(not)?;
            let names: Vec<&str> = apps.iter().map(|(_, n)| n.as_str()).collect();
            // The app's whole name, as it is written: "/notes" and "-notes-" are not "Notes".
            let said = fit.text("app");
            let hits: Vec<usize> = (0..names.len()).filter(|i| words::exact(names[*i]) == words::exact(said)).collect();
            let [i] = hits[..] else { return Err(not()) };
            if what == Do::OpenThe && !THE_APPS.contains(&apps[i].0.as_str()) {
                return Err(not());
            }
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
        Do::VolumeIt(by) => {
            // "it" is the volume only right after a volume line of this lane.
            if !world.volume_line_before() {
                return Err(not());
            }
            return resolved(Do::VolumeBy(by), fit, world);
        }
        Do::VolumeTo(way) => {
            let (n, before) = (fit.number("n").ok_or_else(not)?, world.volume().ok_or_else(not)?);
            // "Down to 60" at 40 is a slip in one of the two, and which one is not for this crate to say.
            if (n - before) * way < 0 {
                return Err(not());
            }
            let mut plan = resolved(Do::Volume, fit, world)?;
            // Up while muted unmutes, as "volume up" does.
            if let (Answer::Do { steps, undo, .. }, true) = (&mut plan, way > 0 && world.muted() == Some(true)) {
                steps.insert(0, step("shell", "set_mute", json!({ "muted": false })));
                undo.insert(0, step("shell", "set_mute", json!({ "muted": true })));
            }
            return Ok(plan);
        }
        Do::BrightnessTo(way) => {
            let (n, before) = (fit.number("n").ok_or_else(not)?, world.brightness().ok_or_else(not)?);
            if (n - before) * way < 0 {
                return Err(not());
            }
            return resolved(Do::Brightness, fit, world);
        }
        Do::Desktop => done(vec![step("shell", "show_desktop", json!({}))], "This is your desktop. Open windows are in the dock.", vec![]),
        Do::VolumeMax => {
            let mut steps = Vec::new();
            let mut undo = Vec::new();
            // As the volume key does: hearing nothing is not an answer.
            if world.muted() == Some(true) {
                steps.push(step("shell", "set_mute", json!({ "muted": false })));
                undo.push(step("shell", "set_mute", json!({ "muted": true })));
            }
            steps.push(step("shell", "set_volume", json!({ "level": 100 })));
            if let Some(v) = world.volume().filter(|v| *v != 100) {
                undo.push(step("shell", "set_volume", json!({ "level": v })));
            }
            done(steps, "Volume 100.", undo)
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

/// A date as a line says it where the weekday is not enough: "Sun 27 December".
pub(crate) fn short_date(date: NaiveDate) -> String {
    date.format("%a %-d %B").to_string()
}

fn hhmm(t: NaiveTime) -> String {
    t.format("%H:%M").to_string()
}

/// Where an event of several days ends, as a line says it: "Sun 27 December", with the time if it has one.
pub(crate) fn until_words(e: &Event) -> String {
    match e.end {
        Some(end) => format!("{} {}", short_date(end.date()), hhmm(end.time())),
        None => short_date(e.until),
    }
}

/// Whether `e` takes the whole of `day`: it has no time, or it began before the day and goes on after it.
pub(crate) fn takes_all_of(e: &Event, day: NaiveDate) -> bool {
    e.time.is_none() || (e.date < day && e.until > day)
}

/// The order of a day: what is on from before, and all day, first; then by the hour it begins.
pub(crate) fn order_on(on: &mut Vec<&Event>, day: NaiveDate) {
    on.sort_by_key(|e| if e.date == day { e.time } else { None });
}

/// One event as a line of its day. An event of several days says how long it goes on.
fn item_of(e: &Event, day: NaiveDate) -> String {
    let more = if e.until > day { format!(", until {}", until_words(e)) } else { String::new() };
    if takes_all_of(e, day) {
        return format!("All day: {}{more}", e.title);
    }
    match (e.time, e.end) {
        (Some(_), Some(end)) if e.date < day => format!("Until {}: {}", hhmm(end.time()), e.title),
        (Some(t), _) if e.date == day => format!("{} {}{more}", hhmm(t), e.title),
        _ => e.title.clone(),
    }
}

/// How far a listing of the calendar can be trusted to be all there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whole {
    /// Read whole: "nothing" and "yes" may be said.
    Yes,
    /// An entry could not be read, or an event repeats: the listing may be short.
    Unread,
    /// Nothing failed, but Google was not asked about these days lately: what is stored may not have what Google holds.
    NotChecked,
}

impl From<bool> for Whole {
    fn from(whole: bool) -> Whole {
        if whole { Whole::Yes } else { Whole::Unread }
    }
}

/// Said after a listing that may be short because Google was not asked just now.
pub(crate) const NOT_CHECKED: &str = "Google Calendar was not checked just now.";

/// Said after a listing that may leave something out: an entry that could not be read, an event that repeats, a day that Google
/// was not asked about lately. What is listed is true; it may not be all.
pub(crate) const NOT_WHOLE: &str = "Some entries could not be read.";

/// What to say of a day, once its events are read. An event is on every day from its first to its last. `None` for a day
/// with nothing listed when the calendar is not whole: "nothing" is said of a whole one only.
pub fn day_words(date: NaiveDate, now: NaiveDateTime, events: &[Event], whole: impl Into<Whole>) -> Option<String> {
    let whole: Whole = whole.into();
    let today = now.date();
    // Only today on is asked of the calendar, and not far: a day outside is not read.
    if date < today || date > today.checked_add_days(Days::new(REACH_DAYS))? {
        return None;
    }
    let day = if date == today {
        "Today".to_string()
    } else if Some(date) == today.checked_add_days(Days::new(1)) {
        "Tomorrow".to_string()
    } else {
        date.format("%A %-d %B").to_string()
    };
    let mut on: Vec<&Event> = events.iter().filter(|e| e.is_on(date)).collect();
    order_on(&mut on, date);
    if on.is_empty() {
        return (whole == Whole::Yes).then(|| format!("{day}: nothing in your calendar."));
    }
    let mut lines: Vec<String> = on.iter().map(|e| item_of(e, date)).collect();
    match whole {
        Whole::Yes => {}
        Whole::Unread => lines.push(NOT_WHOLE.into()),
        Whole::NotChecked => lines.push(NOT_CHECKED.into()),
    }
    Some(format!("{day}:\n{}", lines.join("\n")))
}

/// How many days on from today the calendar is read for (the shell lists 60).
pub(crate) const REACH_DAYS: u64 = 59;

#[cfg(test)]
mod tests;
