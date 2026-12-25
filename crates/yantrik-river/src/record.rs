//! The day, made from records and nothing else (#1946). Records in, a [`Day`] and one line of words for every knot out.
//! No window, no clock, no file: the caller reads the sources and says whether each could be read, so every rule
//! here is tested alone. No record, no light: nothing in this file is example data.
//!
//! What counts toward `flow` (how much happened), and how much: each record adds [`WEIGHT`] to the quarter of an hour
//! it falls in (an event adds it to every quarter it spans); a quarter with [`FULL`] or more is full (1.0).

use crate::{Day, Kind, Moment};

/// One record adds this much to a quarter of an hour.
pub const WEIGHT: f32 = 1.0;
/// An all-day event, or one that began before today, adds this much to each quarter it covers: a light band, lighter
/// than anything that happened at a time.
pub const BAND: f32 = 0.5;
/// No line is longer than this many characters.
pub const MAX_LINE_CHARS: usize = 200;
/// A quarter of an hour with this much in it is full.
pub const FULL: f32 = 4.0;
/// Acts of one kind this close together (minutes, one after the next) are one knot.
pub const GROUP_MINUTES: f32 = 5.0;
/// The short name under a knot in the picture.
pub const NAME_CHARS: usize = 40;

/// How an event sits in today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// Starts and ends on today's clock.
    Timed,
    /// A day, not a time: a light band over every hour of today.
    AllDay,
    /// Began before today (yesterday or earlier): a light band from midnight to its end.
    Carried,
}

/// A calendar event that touches today. Minutes from midnight.
#[derive(Clone, Debug, PartialEq)]
pub struct EventRec { pub title: String, pub start: f32, pub end: f32, pub span: Span }

impl EventRec {
    pub fn timed(title: &str, start: f32, end: f32) -> EventRec {
        EventRec { title: title.to_string(), start, end, span: Span::Timed }
    }
    pub fn all_day(title: &str) -> EventRec {
        EventRec { title: title.to_string(), start: 0.0, end: 1439.0, span: Span::AllDay }
    }
    /// An event that began before today and ends at `end` (minutes; 1439 when it goes on past today).
    pub fn carried(title: &str, end: f32) -> EventRec {
        EventRec { title: title.to_string(), start: 0.0, end, span: Span::Carried }
    }
}
/// A promise or reminder. `due` is minutes from midnight; `done` as the record says.
#[derive(Clone, Debug, PartialEq)]
pub struct PromiseRec { pub text: String, pub due: f32, pub done: bool }
/// A mail judged worth the person's time (#1828). Not on main yet: no source is wired, so none is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct MailRec { pub subject: String, pub at: f32 }
/// What a mind made or changed today, from a receipt.
#[derive(Clone, Debug, PartialEq)]
#[derive(Default)]
pub struct MadeRec {
    /// The sentence for one of them: "Stand-up was added to your calendar."
    pub what: String,
    pub at: f32,
    /// What kind of act, and who did it: those of one group within [`GROUP_MINUTES`] of each other are one knot. Empty:
    /// never grouped.
    pub group: String,
    /// The sentence for several, with `{N}` where the number goes, said as a word ("Four things were added to ...").
    pub many: String,
    /// The object's own name, said when the knot is chosen.
    pub label: String,
    /// The object's own id, when the app gave one: only distinct objects are counted.
    pub id: String,
    /// The sentence for several changes of one thing or of things without ids ("{who} made {n} changes in ..."), with
    /// `{N}` and `{n}` as in `many`. Empty for an act that is not a change.
    pub changes: String,
}

/// What the picture and the eye's sentence need of a knot beyond its line: its short name, when it ends, and what is said
/// only when it is chosen. One for each of the day's moments, in the same order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub name: String,
    pub end: Option<f32>,
    /// An event that began before today: it is on until `end`, and said as "<name>, until 14:00."
    pub carried: bool,
    pub more: String,
}

/// A source: what it held, or that it could not be read (never left out in silence).
#[derive(Clone, Debug, PartialEq)]
pub enum Source<T> { Read(Vec<T>), Unreadable }

pub struct Records {
    pub events: Source<EventRec>,
    /// How many calendar events had a time that could not be read: counted and said, never dropped in silence.
    pub unread_events: usize,
    pub promises: Source<PromiseRec>,
    pub mail: Source<MailRec>,
    pub made: Source<MadeRec>,
}

/// Who is looking: Private mode and the lock screen are respected here, before anything is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard { Open, Private, Locked }

/// Which record a knot came from: the source, and the place in the list that source gave. The shell keeps its own
/// lists, so it alone knows what the real thing is; nothing of the record itself leaves with this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin { Event(usize), Promise(usize), Mail(usize), Made(usize) }

#[derive(Clone, Debug)]
pub struct Built {
    pub day: Day,
    /// One line for each of `day.moments`, in the same order.
    pub lines: Vec<String>,
    /// More about each of `day.moments`, in the same order.
    pub notes: Vec<Note>,
    /// Where each of `day.moments` came from, in the same order.
    pub origins: Vec<Origin>,
    /// What could not be read, as sentences for the person.
    pub unreadable: Vec<String>,
    /// The one sentence for the bottom of the screen when the eye rests on nothing.
    pub summary: String,
}

impl Built {
    /// What the river says with the eye at `eye` (the clock's `day.now` is "now"): the one rule, `words::eye_sentence`,
    /// over the knots this day has. Empty when there is nothing on record and everything was read.
    pub fn says_at(&self, eye: f32) -> String {
        use crate::words::{eye_sentence, Seen};
        let seen: Vec<Seen> = self
            .day
            .moments
            .iter()
            .enumerate()
            .map(|(i, m)| Seen {
                at: m.at,
                end: self.notes.get(i).and_then(|n| n.end),
                kind: m.kind,
                name: self.notes.get(i).map_or("", |n| n.name.as_str()),
                line: &self.lines[i],
                carried: self.notes.get(i).is_some_and(|n| n.carried),
                waits: m.waits,
            })
            .collect();
        eye_sentence(&seen, self.day.now, eye, unread_of(&self.unreadable))
    }
}

/// Said when something made today is stamped later than now: the clock was set back, and it is not drawn as done.
pub const LATER_THAN_NOW: &str = "Something made today is stamped later than now, so it is left out. Was the clock changed?";

/// The sentence for a calendar that cannot be read at all.
pub const CALENDAR_UNREADABLE: &str = "I cannot read your calendar just now.";

/// What the sentences of `Built::unreadable` come to: the calendar, or only some part, or nothing.
pub fn unread_of(sentences: &[String]) -> crate::words::Unread {
    use crate::words::Unread;
    if sentences.iter().any(|s| s == CALENDAR_UNREADABLE) {
        Unread::Calendar
    } else if sentences.is_empty() {
        Unread::No
    } else {
        Unread::Part
    }
}

fn clock(m: f32) -> String {
    let t = m.clamp(0.0, 1439.0) as u32;
    format!("{:02}:{:02}", t / 60, t % 60)
}

/// A character that turns the text around or cannot be seen: nothing a title may carry into a sentence.
fn unseen(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200b}'..='\u{200f}' | '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{61c}' | '\u{2060}'..='\u{2064}' | '\u{ad}')
}

/// One line of words from `text`: line breaks and every other control character become spaces, and a line over `max`
/// characters ends in an ellipsis at exactly `max`.
pub fn tidy(text: &str, max: usize) -> String {
    let flat: String = text.chars().filter(|c| !unseen(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A count as a word for small numbers: "four"; digits past twelve.
pub fn number(n: usize) -> String {
    const WORDS: [&str; 13] = ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
    WORDS.get(n).map_or_else(|| n.to_string(), |w| w.to_string())
}

pub(crate) fn capital(w: &str) -> String {
    let mut c = w.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// "A, B and C." for what was named; nothing when nothing was.
pub(crate) fn join_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one}."),
        [init @ .., last] => format!("{} and {last}.", init.join(", ")),
    }
}

fn inside(m: f32) -> bool {
    (0.0..DAY_END).contains(&m)
}
const DAY_END: f32 = 1440.0;

/// Make the day from the records. Under `Private` or `Locked` nothing of the person is drawn or said.
pub fn build(records: &Records, now: f32, guard: Guard) -> Built {
    let mut day = Day { now, flow: [0.0; 96], moments: Vec::new() };
    match guard {
        Guard::Locked => return Built { day, lines: vec![], notes: vec![], origins: vec![], unreadable: vec![], summary: String::new() },
        Guard::Private => return Built { day, lines: vec![], notes: vec![], origins: vec![], unreadable: vec![], summary: "Private mode is on.".into() },
        Guard::Open => {}
    }
    let mut counts = [0.0f32; 96];
    let mut knots: Vec<(Moment, String, Origin, Note)> = Vec::new();
    let mut unreadable = Vec::new();
    let mut bump = |from: f32, to: f32, weight: f32| {
        let a = (from / 15.0) as usize;
        let b = if to > from { ((to / 15.0).ceil() as usize).saturating_sub(1).max(a) } else { a };
        for q in a..=b.min(95) {
            counts[q] += weight;
        }
    };
    match &records.events {
        Source::Read(v) => {
            for (i, e) in v.iter().enumerate().filter(|(_, e)| inside(e.start)) {
                let title = tidy(&e.title, MAX_LINE_CHARS);
                let (weight, words) = match e.span {
                    Span::Timed => (WEIGHT, format!("{title}, {} to {}.", clock(e.start), clock(e.end))),
                    Span::AllDay => (BAND, format!("{title}, all day.")),
                    Span::Carried => (BAND, format!("{title}, began before today, until {}.", clock(e.end))),
                };
                bump(e.start, e.end, weight);
                let end = (e.span != Span::AllDay).then_some(e.end);
                let note = Note { name: tidy(&e.title, NAME_CHARS), end, carried: e.span == Span::Carried, more: String::new() };
                knots.push((Moment { at: e.start, kind: Kind::Meeting, waits: false }, words, Origin::Event(i), note));
            }
        }
        Source::Unreadable => unreadable.push(CALENDAR_UNREADABLE.to_string()),
    }
    match records.unread_events {
        0 => {}
        1 => unreadable.push("One event could not be read.".to_string()),
        n => unreadable.push(format!("{} events could not be read.", capital(&number(n)))),
    }
    match &records.promises {
        Source::Read(v) => {
            for (i, p) in v.iter().enumerate().filter(|(_, p)| inside(p.due)) {
                bump(p.due, p.due, WEIGHT);
                let waits = !p.done && p.due <= now;
                let state = if p.done { "done" } else if waits { "still waiting" } else { "not yet due" };
                let note = Note { name: tidy(&p.text, NAME_CHARS), ..Note::default() };
                knots.push((Moment { at: p.due, kind: Kind::Promise, waits }, format!("{}, due {}, {}.", tidy(&p.text, MAX_LINE_CHARS), clock(p.due), state), Origin::Promise(i), note));
            }
        }
        Source::Unreadable => unreadable.push("I cannot read your promises just now.".to_string()),
    }
    match &records.mail {
        Source::Read(v) => {
            for (i, m) in v.iter().enumerate().filter(|(_, m)| inside(m.at)) {
                bump(m.at, m.at, WEIGHT);
                let note = Note { name: tidy(&m.subject, NAME_CHARS), ..Note::default() };
                knots.push((Moment { at: m.at, kind: Kind::Mail, waits: false }, tidy(&m.subject, MAX_LINE_CHARS), Origin::Mail(i), note));
            }
        }
        Source::Unreadable => unreadable.push("I cannot read your mail just now.".to_string()),
    }
    match &records.made {
        Source::Read(v) => {
            // The clock is read before the receipts: one of this minute or the next is not "later".
            let (mut made, later): (Vec<(usize, &MadeRec)>, Vec<(usize, &MadeRec)>) =
                v.iter().enumerate().filter(|(_, m)| inside(m.at)).partition(|(_, m)| m.at <= now + 2.0);
            if !later.is_empty() {
                unreadable.push(LATER_THAN_NOW.to_string());
            }
            made.sort_by(|a, b| a.1.at.total_cmp(&b.1.at));
            for cluster in crate::made::clusters(&made) {
                let (first, rec) = made[cluster[0]];
                for k in &cluster {
                    bump(made[*k].1.at, made[*k].1.at, WEIGHT);
                }
                let (words, more) = crate::made::said(&cluster.iter().map(|k| made[*k].1).collect::<Vec<_>>());
                // Several are not named after the first of them.
                let one = more.is_empty() && !rec.label.trim().is_empty();
                let name = if one { rec.label.clone() } else { words.trim_end_matches('.').to_string() };
                let note = Note { name: tidy(&name, NAME_CHARS), end: None, carried: false, more: tidy(&more, MAX_LINE_CHARS) };
                knots.push((Moment { at: rec.at, kind: Kind::Made, waits: false }, words, Origin::Made(first), note));
            }
        }
        Source::Unreadable => unreadable.push("I cannot read what was made today just now.".to_string()),
    }
    knots.sort_by(|a, b| a.0.at.total_cmp(&b.0.at));
    for (q, c) in counts.iter().enumerate() {
        day.flow[q] = (c / FULL).min(1.0);
    }
    let summary = match (knots.len(), unreadable.is_empty()) {
        (0, true) => "Nothing on record for today yet.".to_string(),
        (0, false) => "Part of today could not be read.".to_string(),
        (n, true) => format!("{n} on record for today."),
        (n, false) => format!("{n} on record for today; part of it could not be read."),
    };
    let mut origins = Vec::with_capacity(knots.len());
    let mut lines = Vec::with_capacity(knots.len());
    let mut notes = Vec::with_capacity(knots.len());
    for (moment, line, origin, note) in knots {
        day.moments.push(moment);
        lines.push(tidy(&line, MAX_LINE_CHARS));
        origins.push(origin);
        notes.push(note);
    }
    Built { day, lines, notes, origins, unreadable, summary }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_knot_says_which_record_it_came_from_in_the_same_order() {
        let mut r = none();
        r.made = Source::Read(vec![MadeRec { what: "late".into(), at: 900.0, ..MadeRec::default() }, MadeRec { what: "mid".into(), at: 500.0, ..MadeRec::default() }]);
        r.events = Source::Read(vec![EventRec::timed("early", 60.0, 90.0)]);
        r.promises = Source::Read(vec![PromiseRec { text: "p".into(), due: 700.0, done: false }]);
        let b = build(&r, 1000.0, Guard::Open);
        assert_eq!(b.origins, vec![Origin::Event(0), Origin::Made(1), Origin::Promise(0), Origin::Made(0)]);
        assert_eq!(b.origins.len(), b.day.moments.len());
        assert!(build(&r, 1000.0, Guard::Private).origins.is_empty());
    }

    #[test]
    fn the_river_says_what_is_so_now_and_after_its_end_the_next_thing() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::timed("Stand-up", 600.0, 630.0), EventRec::timed("Review", 660.0, 700.0)]);
        let at = |now: f32| {
            let b = build(&r, now, Guard::Open);
            b.says_at(now)
        };
        assert_eq!(at(617.0), "Stand-up is on until 10:30.");
        assert_eq!(at(640.0), "Review is in 20 minutes.");
        assert_eq!(at(701.0), "Nothing more today.");
    }

    fn none() -> Records {
        Records { events: Source::Read(vec![]), unread_events: 0, promises: Source::Read(vec![]), mail: Source::Read(vec![]), made: Source::Read(vec![]) }
    }

    #[test]
    fn an_event_whose_time_cannot_be_read_is_counted_and_said() {
        let mut r = none();
        r.unread_events = 1;
        let b = build(&r, 600.0, Guard::Open);
        assert_eq!(b.unreadable, vec!["One event could not be read."]);
        assert_ne!(b.summary, "Nothing on record for today yet.", "an unread event is not an empty day");
        r.unread_events = 3;
        assert_eq!(build(&r, 600.0, Guard::Open).unreadable, vec!["Three events could not be read."]);
        r.unread_events = 0;
        assert!(build(&r, 600.0, Guard::Open).unreadable.is_empty());
        r.unread_events = 2;
        assert!(build(&r, 600.0, Guard::Private).unreadable.is_empty(), "nothing is said under Private mode");
    }

    #[test]
    fn an_empty_day_is_a_thin_dark_river_with_its_one_line() {
        let b = build(&none(), 600.0, Guard::Open);
        assert!(b.day.moments.is_empty() && b.lines.is_empty());
        assert!(b.day.flow.iter().all(|f| *f == 0.0));
        assert_eq!(b.summary, "Nothing on record for today yet.");
        assert!(b.unreadable.is_empty());
    }

    #[test]
    fn an_event_is_a_meeting_with_its_words_and_ahead_of_now_too() {
        let mut r = none();
        r.events = Source::Read(vec![
            EventRec::timed("Standup", 540.0, 555.0),
            EventRec::timed("Dentist", 900.0, 960.0),
        ]);
        let b = build(&r, 600.0, Guard::Open);
        assert_eq!(b.day.moments.len(), 2);
        assert_eq!(b.day.moments[0].kind, Kind::Meeting);
        assert_eq!(b.day.moments[1].at, 900.0);
        assert_eq!(b.lines[0], "Standup, 09:00 to 09:15.");
        assert_eq!(b.lines[1], "Dentist, 15:00 to 16:00.");
        assert!(!b.day.moments[1].waits);
    }

    #[test]
    fn a_promise_waits_only_when_due_and_not_done() {
        let mut r = none();
        r.promises = Source::Read(vec![
            PromiseRec { text: "Send the plan".into(), due: 500.0, done: false },
            PromiseRec { text: "Call back".into(), due: 520.0, done: true },
            PromiseRec { text: "Book flights".into(), due: 1000.0, done: false },
        ]);
        let b = build(&r, 600.0, Guard::Open);
        let w: Vec<bool> = b.day.moments.iter().map(|m| m.waits).collect();
        assert_eq!(w, vec![true, false, false], "due and not done waits; done does not; not yet due does not");
        assert!(b.day.moments.iter().all(|m| m.kind == Kind::Promise));
        assert!(b.lines[1].contains("done"));
    }

    #[test]
    fn what_a_mind_made_is_made() {
        let mut r = none();
        r.made = Source::Read(vec![MadeRec { what: "Added the dentist to your calendar".into(), at: 630.0, ..MadeRec::default() }]);
        let b = build(&r, 700.0, Guard::Open);
        assert_eq!(b.day.moments[0].kind, Kind::Made);
        assert_eq!(b.lines[0], "Added the dentist to your calendar", "the time is not said twice");
    }

    #[test]
    fn no_mail_is_drawn_when_no_source_gives_any() {
        let b = build(&none(), 600.0, Guard::Open);
        assert!(b.day.moments.iter().all(|m| m.kind != Kind::Mail));
        let mut r = none();
        r.mail = Source::Read(vec![MailRec { subject: "Contract".into(), at: 480.0 }]);
        assert_eq!(build(&r, 600.0, Guard::Open).day.moments[0].kind, Kind::Mail);
    }

    #[test]
    fn flow_counts_the_same_records_and_nothing_else() {
        let mut r = none();
        // 09:00 quarter is index 36. Two promises and a made thing there: 3 of FULL 4.
        r.promises = Source::Read(vec![
            PromiseRec { text: "a".into(), due: 541.0, done: true },
            PromiseRec { text: "b".into(), due: 545.0, done: true },
        ]);
        r.made = Source::Read(vec![MadeRec { what: "x".into(), at: 550.0, ..MadeRec::default() }]);
        // An event spans quarters 40 and 41 (10:00 to 10:30 is 40 and 41).
        r.events = Source::Read(vec![EventRec::timed("e", 600.0, 630.0)]);
        let f = build(&r, 700.0, Guard::Open).day.flow;
        assert_eq!(f[36], 3.0 * WEIGHT / FULL);
        assert_eq!(f[40], WEIGHT / FULL);
        assert_eq!(f[41], WEIGHT / FULL);
        assert_eq!(f[39], 0.0);
        assert_eq!(f[42], 0.0);
    }

    #[test]
    fn flow_never_passes_one() {
        let mut r = none();
        r.made = Source::Read((0..9).map(|i| MadeRec { what: format!("m{i}"), at: 600.0 + i as f32, ..MadeRec::default() }).collect());
        assert_eq!(build(&r, 700.0, Guard::Open).day.flow[40], 1.0);
    }

    #[test]
    fn a_source_that_cannot_be_read_is_said() {
        let mut r = none();
        r.events = Source::Unreadable;
        r.made = Source::Unreadable;
        let b = build(&r, 600.0, Guard::Open);
        assert_eq!(b.unreadable, vec!["I cannot read your calendar just now.", "I cannot read what was made today just now."]);
        assert_ne!(b.summary, "Nothing on record for today yet.", "an unreadable source is not an empty day");
    }

    #[test]
    fn private_mode_and_the_lock_screen_draw_and_say_nothing_of_the_person() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::timed("Therapy", 540.0, 600.0)]);
        for g in [Guard::Private, Guard::Locked] {
            let b = build(&r, 600.0, g);
            assert!(b.day.moments.is_empty() && b.lines.is_empty() && b.unreadable.is_empty());
            assert!(b.day.flow.iter().all(|f| *f == 0.0));
            assert!(!b.summary.contains("Therapy"));
        }
        assert_eq!(build(&r, 600.0, Guard::Locked).summary, "");
        assert_eq!(build(&r, 600.0, Guard::Private).summary, "Private mode is on.");
    }

    #[test]
    fn moments_are_in_time_order_and_lines_match() {
        let mut r = none();
        r.made = Source::Read(vec![MadeRec { what: "late".into(), at: 900.0, ..MadeRec::default() }]);
        r.events = Source::Read(vec![EventRec::timed("early", 60.0, 90.0)]);
        let b = build(&r, 1000.0, Guard::Open);
        assert_eq!(b.day.moments[0].at, 60.0);
        assert!(b.lines[0].starts_with("early") && b.lines[1].contains("late"));
    }

    #[test]
    fn a_record_outside_the_day_is_not_drawn() {
        let mut r = none();
        r.made = Source::Read(vec![MadeRec { what: "x".into(), at: -5.0, ..MadeRec::default() }, MadeRec { what: "y".into(), at: 1440.0, ..MadeRec::default() }]);
        assert!(build(&r, 600.0, Guard::Open).day.moments.is_empty());
    }

    #[test]
    fn an_all_day_event_is_a_light_band_over_the_whole_day_and_a_line() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::all_day("Offsite")]);
        let b = build(&r, 600.0, Guard::Open);
        assert_eq!(b.day.moments.len(), 1, "it is said, not left out");
        assert_eq!(b.day.moments[0].kind, Kind::Meeting);
        assert_eq!(b.lines[0], "Offsite, all day.");
        assert!(b.day.flow.iter().all(|f| (*f - BAND / FULL).abs() < 1e-6), "a band over every hour of the day, lighter than a timed event");
        assert!(BAND < WEIGHT);
        assert_ne!(b.summary, "Nothing on record for today yet.");
    }

    #[test]
    fn an_event_that_began_before_today_is_a_band_up_to_its_end_and_a_line() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::carried("Retreat", 660.0)]);
        let b = build(&r, 600.0, Guard::Open);
        assert_eq!(b.lines[0], "Retreat, began before today, until 11:00.");
        assert_eq!(b.day.moments[0].at, 0.0);
        assert!((0..44).all(|q| (b.day.flow[q] - BAND / FULL).abs() < 1e-6), "00:00 to 11:00");
        assert!((44..96).all(|q| b.day.flow[q] == 0.0));
        assert_ne!(b.summary, "Nothing on record for today yet.");
    }

    fn made(what: &str, at: f32, group: &str, label: &str) -> MadeRec {
        MadeRec { what: what.into(), at, group: group.into(), many: format!("{{N}} things were {group}."), label: label.into(), ..MadeRec::default() }
    }

    #[test]
    fn several_of_one_kind_within_five_minutes_are_one_knot_and_each_is_named_when_chosen() {
        let mut r = none();
        r.made = Source::Read(vec![
            made("A was added.", 600.0, "added", "A"),
            made("B was added.", 603.0, "added", "B"),
            made("C was added.", 607.0, "added", "C"),
            made("D was added.", 611.0, "added", "D"),
        ]);
        let b = build(&r, 700.0, Guard::Open);
        assert_eq!(b.day.moments.len(), 1);
        assert_eq!(b.lines[0], "Four things were added.");
        assert_eq!(b.notes[0].more, "\"A\", \"B\", \"C\" and \"D\".");
        assert_eq!(b.day.moments[0].at, 600.0);
        assert_eq!(b.origins[0], Origin::Made(0));
    }

    #[test]
    fn a_gap_of_more_than_five_minutes_or_another_kind_starts_another_knot() {
        let mut r = none();
        r.made = Source::Read(vec![
            made("A was added.", 600.0, "added", "A"),
            made("B was added.", 606.0, "added", "B"),
            made("N was changed.", 607.0, "changed", "N"),
            made("odd", 608.0, "", ""),
            made("odd", 609.0, "", ""),
        ]);
        let b = build(&r, 700.0, Guard::Open);
        assert_eq!(b.day.moments.len(), 5, "no two of these go together: {:?}", b.lines);
        assert_eq!(b.lines[0], "A was added.");
    }

    #[test]
    fn a_lone_act_keeps_its_own_sentence_and_names_nothing_more() {
        let mut r = none();
        r.made = Source::Read(vec![made("Stand-up was added to your calendar.", 600.0, "added", "Stand-up")]);
        let b = build(&r, 700.0, Guard::Open);
        assert_eq!(b.lines[0], "Stand-up was added to your calendar.");
        assert_eq!(b.notes[0].more, "");
        assert_eq!(b.notes[0].name, "Stand-up");
    }

    #[test]
    fn a_timed_event_keeps_its_end_for_the_eye_to_know_what_is_on() {
        let mut r = none();
        r.events = Source::Read(vec![EventRec::timed("Lunch with Priya", 780.0, 840.0), EventRec::all_day("Offsite")]);
        let b = build(&r, 700.0, Guard::Open);
        let lunch = b.lines.iter().position(|l| l == "Lunch with Priya, 13:00 to 14:00.").unwrap();
        assert_eq!(b.notes[lunch].end, Some(840.0));
        assert_eq!(b.notes[lunch].name, "Lunch with Priya");
        let off = b.lines.iter().position(|l| l.starts_with("Offsite")).unwrap();
        assert_eq!(b.notes[off].end, None, "a band is not 'on' at an hour");
    }

    #[test]
    fn a_line_is_one_line_of_at_most_two_hundred_characters() {
        assert_eq!(tidy("a\nb\r\nc\td\u{7}e\u{85}f", 200), "a b  c d e f");
        let long = "x".repeat(500);
        let t = tidy(&long, 200);
        assert_eq!(t.chars().count(), 200);
        assert!(t.ends_with('…'));
        assert_eq!(tidy("short", 200), "short");
        assert_eq!(tidy(&"é".repeat(200), 200).chars().count(), 200, "exactly the cap is kept whole");
        let mut r = none();
        r.events = Source::Read(vec![EventRec::timed(&format!("Line\nbreak {long}"), 540.0, 555.0)]);
        r.made = Source::Read(vec![MadeRec { what: format!("a\u{1b}[31m{long}"), at: 600.0, ..MadeRec::default() }]);
        let b = build(&r, 700.0, Guard::Open);
        for l in &b.lines {
            assert!(l.chars().count() <= 200 && !l.chars().any(char::is_control), "{l:?}");
        }
    }
}
