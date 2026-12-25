//! A reminder or a calendar entry in one line, with no AI (#1971): the person's words as a line that is **shown
//! first** and written only when they press Add. Nothing here writes anything: it returns [`Answer::Confirm`],
//! and the steps in it are the shell's to do once the person presses Add, never before and never for them.
//!
//! **The sentences, exactly these and no others:**
//! * `remind me to {what} {when}` and `remind me {when} to {what}`
//! * `add {what} to my calendar {when}`, the same `for {duration}`, and `put {what} in my calendar {when}`
//!
//! `{when}` is a day and a clock time in either order (`at 5`, `at 17:00`, `at 5 pm`, `at 5:30pm`, `today`,
//! `tomorrow`, `on friday`, `next friday`, `on 3 january`, `on january 3`) or `in 20 minutes` / `in 2 hours`.
//! A day with no time is not a reminder; for an event it is an all-day one.
//!
//! **Silence before a wrong act.** Anything not exactly that is `None` here and goes on to the rest of the crate
//! and then to the mind, as it always did. `{what}` is kept word for word (only its first letter raised); if it
//! holds a word of time, of repeating, of joining or pointing, a name that has another reading, a digit or
//! any mark, nothing is taken. A time that never happens or happens twice (the clocks change), a 29 February
//! that does not exist, a weekday that is today, and a date or time already gone are not taken, and nothing
//! is moved to a day nearby.
//!
//! **"at 5" with no am or pm** is the first reading between 07:00 and 21:59 that is ahead of now, on the day
//! said or, with no day, today and then tomorrow. The line always shows the 24-hour time and the day in words.

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use serde_json::json;

use crate::words::Word;
use crate::{step, Answer, World, Zone, MADE};

/// How long an event lasts when no duration is said, in minutes.
const EVENT_MINUTES: i64 = 60;
/// How long before an event it is announced, in minutes. (A reminder is announced at its time: 0.)
const EVENT_LEAD: i64 = 10;
/// The longest duration said, in minutes.
const MAX_DURATION: i64 = 12 * 60;
/// The longest "in N minutes" said.
const MAX_IN_MINUTES: i64 = 24 * 60;
/// The most words `{what}` has.
const MAX_WHAT: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Day {
    Today,
    Tomorrow,
    Weekday(Weekday),
    NextWeekday(Weekday),
    Date { month: u32, day: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Clock {
    /// Said in full: 17:00, 5 pm, 12 am.
    Exact(u32, u32),
    /// Said as 1 to 12 with no am or pm.
    Loose(u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum When {
    In(i64),
    At { day: Option<Day>, clock: Option<Clock> },
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Reminder,
    Event,
}

/// Where a moment falls: a time, or a whole day.
#[derive(Clone, Copy)]
enum Slot {
    Time(NaiveDateTime),
    AllDay(NaiveDate),
}

fn weekday(word: &str) -> Option<Weekday> {
    Some(match word {
        "monday" => Weekday::Mon,
        "tuesday" => Weekday::Tue,
        "wednesday" => Weekday::Wed,
        "thursday" => Weekday::Thu,
        "friday" => Weekday::Fri,
        "saturday" => Weekday::Sat,
        "sunday" => Weekday::Sun,
        _ => return None,
    })
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

fn month(word: &str) -> Option<u32> {
    MONTHS.iter().position(|m| *m == word).map(|i| i as u32 + 1)
}

/// 1 or 2 digits, no leading zero, as a number.
fn small(word: &str) -> Option<u32> {
    (matches!(word.len(), 1 | 2) && word.bytes().all(|b| b.is_ascii_digit()) && !word.starts_with('0')).then(|| word.parse().ok())?
}

/// Digits only, up to 4, no leading zero.
fn count(word: &str) -> Option<i64> {
    (matches!(word.len(), 1..=4) && word.bytes().all(|b| b.is_ascii_digit()) && !word.starts_with('0')).then(|| word.parse().ok())?
}

fn parse_clock(t: &[&str]) -> Option<(Clock, usize)> {
    if t.first() != Some(&"at") {
        return None;
    }
    let said = *t.get(1)?;
    // am / pm, attached ("5pm") or the next word ("5 pm").
    let (digits, meridiem, used) = if let Some(d) = said.strip_suffix("am") {
        (d, Some(false), 2)
    } else if let Some(d) = said.strip_suffix("pm") {
        (d, Some(true), 2)
    } else {
        match t.get(2) {
            Some(&"am") => (said, Some(false), 3),
            Some(&"pm") => (said, Some(true), 3),
            _ => (said, None, 2),
        }
    };
    let (h_text, m_text) = digits.split_once(':').map_or((digits, None), |(h, m)| (h, Some(m)));
    let minute = match m_text {
        None => 0,
        Some(m) if m.len() == 2 && m.bytes().all(|b| b.is_ascii_digit()) => m.parse::<u32>().ok().filter(|m| *m < 60)?,
        Some(_) => return None,
    };
    let colon = m_text.is_some();
    // "07:00" and "00:30" are 24-hour as written; the hour of a colon form may have a leading zero.
    let zero_led = colon && h_text.len() == 2 && h_text.starts_with('0') && h_text.bytes().all(|b| b.is_ascii_digit());
    let hour = if zero_led { h_text.parse::<u32>().ok()? } else { small(h_text)? };
    let clock = match meridiem {
        Some(pm) => {
            if zero_led || !(1..=12).contains(&hour) {
                return None;
            }
            Clock::Exact(hour % 12 + if pm { 12 } else { 0 }, minute)
        }
        None if zero_led => Clock::Exact(hour, minute),
        None if (1..=12).contains(&hour) => Clock::Loose(hour, minute),
        None if (13..=23).contains(&hour) => Clock::Exact(hour, minute),
        None => return None,
    };
    Some((clock, used))
}

fn parse_day(t: &[&str]) -> Option<(Day, usize)> {
    match t {
        ["today", ..] => Some((Day::Today, 1)),
        ["tomorrow", ..] => Some((Day::Tomorrow, 1)),
        ["next", w, ..] => weekday(w).map(|w| (Day::NextWeekday(w), 2)),
        ["on", a, b, ..] => {
            if let (Some(day), Some(month)) = (small(a), month(b)) {
                Some((Day::Date { month, day }, 3))
            } else if let (Some(month), Some(day)) = (month(a), small(b)) {
                Some((Day::Date { month, day }, 3))
            } else {
                weekday(a).map(|w| (Day::Weekday(w), 2))
            }
        }
        ["on", a] => weekday(a).map(|w| (Day::Weekday(w), 2)),
        _ => None,
    }
}

/// A span of time said as a count and a unit, in minutes.
fn span(count_word: &str, unit: &str, most: i64) -> Option<i64> {
    let n = count(count_word)?;
    let minutes = match unit {
        "minute" | "minutes" => n,
        "hour" | "hours" => n.checked_mul(60)?,
        _ => return None,
    };
    (1..=most).contains(&minutes).then_some(minutes)
}

fn parse_when(t: &[&str]) -> Option<When> {
    if let ["in", n, unit] = t {
        return span(n, unit, MAX_IN_MINUTES).map(When::In);
    }
    let (mut day, mut clock, mut at) = (None, None, 0);
    while at < t.len() {
        if let (None, Some((c, used))) = (clock, parse_clock(&t[at..])) {
            clock = Some(c);
            at += used;
        } else if let (None, Some((d, used))) = (day, parse_day(&t[at..])) {
            day = Some(d);
            at += used;
        } else {
            return None;
        }
    }
    (day.is_some() || clock.is_some()).then_some(When::At { day, clock })
}

/// "for 30 minutes", "for 2 hours", "for an hour": the words after `for`.
fn parse_duration(t: &[&str]) -> Option<i64> {
    match t {
        ["an", "hour"] => Some(60),
        [n, unit] => span(n, unit, MAX_DURATION),
        _ => None,
    }
}

/// Words that tell of a time, of repeating, of joining, of pointing back, of other people or of
/// something other than one plain thing to remember. None of them is in `{what}`.
const NOT_IN_WHAT: &[&str] = &[
    // time
    "at", "on", "in", "by", "today", "tomorrow", "tonight", "yesterday", "morning", "afternoon", "evening", "night", "noon", "midnight", "days",
    "week", "weeks", "weekend", "weekends", "month", "months", "year", "years", "hour", "hours", "minute", "minutes", "min", "mins", "later", "soon",
    "now", "next", "ago", "am", "pm", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "weekdays", "mondays",
    "tuesdays", "wednesdays", "thursdays", "fridays", "saturdays", "sundays", "mon", "tue", "tues", "wed", "thu", "thur", "thurs", "fri", "sat",
    "sun", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec", "january", "february", "march", "april", "may",
    "june", "july", "august", "september", "october", "november", "december", "christmas", "easter", "birthday",
    // a day in another language: it is the mind's, as "mañana" is (that one is not plain letters)
    "demain", "hier", "hoy", "ayer", "manana", "amanha", "hoje", "ontem", "morgen", "gestern", "heute", "domani", "ieri", "oggi", "aujourdhui",
    "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche", "lunes", "martes", "miercoles", "jueves", "viernes", "sabado", "domingo",
    "montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag", "sonntag", "lunedi", "martedi", "mercoledi", "giovedi", "venerdi", "sabato",
    "domenica", "segunda", "terca", "quarta", "quinta", "sexta",
    // repeating
    "every", "each", "daily", "weekly", "monthly", "yearly", "annually", "fortnightly", "biweekly", "quarterly", "recurring", "repeating", "repeat",
    "always", "often", "regularly", "hourly", "nightly", "repeatedly", "twice", "once", "thrice", "again",
    // a time said in words
    "around", "half", "past", "quarter", "oclock", "o'clock", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "twenty", "thirty", "forty", "fifty", "hundred", "dozen",
    // joining, cutting, conditions
    "then", "and", "or", "but", "if", "unless", "when", "while", "because", "until", "till", "before", "after", "with", "without", "also", "plus",
    "so", "not", "no", "never", "dont", "don't", "except", "instead",
    // pointing at what was said before, or at somebody not named
    "it", "its", "this", "that", "these", "those", "them", "they", "there", "here", "he", "she", "him", "her", "his", "again", "same", "last",
    "previous", "something", "everything", "anything", "nothing", "which", "what", "whatever", "other", "another", "me", "us", "yantrik",
    // other things than a thing to remember
    "remind", "reminder", "reminders", "calendar", "event", "events", "attendee", "attendees", "guest", "guests", "invite", "zoom", "link", "notification",
    "alert", "timer", "alarm", "meeting", "please",
    // a name that is also a word, a month or a day: another reading
    "will", "mark", "bill", "rob", "grant", "art", "rose", "frank", "jack", "sue", "pat", "dawn", "hope", "joy", "faith", "summer", "autumn", "amber",
    "ray", "miles", "major", "bob", "drew", "chase", "page", "cash", "sandy", "jan", "ivy", "holly", "august", "april", "june", "may", "march", "wednesday",
];

/// Words that make a calendar entry something else: a call, a message, or a change to what is there. For a
/// reminder they are fine ("remind me to call mum"); for an entry they are another app's, or the mind's.
const NOT_IN_AN_ENTRY: &[&str] = &[
    "call", "phone", "ring", "text", "sms", "email", "mail", "message", "dm", "whatsapp", "cancel", "delete", "remove", "move", "reschedule", "rename",
    "invitation", "details", "info", "update", "change", "edit", "share", "send", "open", "close", "lock", "mute", "unmute",
];

/// A verb that takes "at" for its object ("look at the board"): when `{what}` ends in one and "at" follows, the "at"
/// may belong to the verb and not to a time, so it is not taken.
const TAKES_AT: &[&str] = &["look", "looking", "glance", "stare", "peek", "laugh", "shout", "wave", "smile", "aim", "point", "arrive", "gaze", "glare", "yell", "marvel"];

/// A last word that leaves the thing unfinished ("pack for"): what comes next was meant to belong to it.
const DANGLING: &[&str] = &["for", "to", "of", "from", "about", "the", "a", "an", "my", "your", "our", "into", "onto", "over", "under", "as", "like", "than"];

/// `{what}`: plain words, one to eight, kept as typed. Letters of the English alphabet only: a word of another
/// language may be a time (mañana) or a name, and is the mind's.
fn what_ok(what: &[&Word], kind: Kind) -> bool {
    !what.is_empty()
        && what.len() <= MAX_WHAT
        && what.iter().all(|w| {
            let plain = w.raw.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '-' | '\'' | '\u{2019}')) && w.raw.chars().any(|c| c.is_ascii_alphabetic());
            plain && !NOT_IN_WHAT.contains(&w.low.as_str()) && !(kind == Kind::Event && NOT_IN_AN_ENTRY.contains(&w.low.as_str()))
        })
        && what.last().is_some_and(|w| !DANGLING.contains(&w.low.as_str()))
        // One capitalised word alone is a person: "add Dana to my calendar" is about her, not an entry.
        && !(kind == Kind::Event && what.len() == 1 && what[0].raw.chars().next().is_some_and(char::is_uppercase))
}

/// The words as the title: word for word, the first letter raised.
fn title_of(what: &[&Word]) -> String {
    let joined = what.iter().map(|w| w.raw.as_str()).collect::<Vec<_>>().join(" ");
    let mut c = joined.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// What the sentence says: the title, when, how long and what kind. `None` if it is not one of the shapes
/// (or is, with something in it that is not accounted for).
struct Said {
    title: String,
    when: When,
    minutes: Option<i64>,
    kind: Kind,
}

fn sentence(words: &[Word]) -> Option<Said> {
    let low: Vec<&str> = words.iter().map(|w| w.low.as_str()).collect();
    let refs: Vec<&Word> = words.iter().collect();
    match low.as_slice() {
        ["remind", "me", "to", ..] => {
            // remind me to {what} {when}: the only split whose {what} holds no word of time.
            let mut found = Vec::new();
            for k in 4..=low.len().saturating_sub(1) {
                if low[k] == "at" && TAKES_AT.contains(&low[k - 1]) {
                    continue;
                }
                if let (true, Some(when)) = (what_ok(&refs[3..k], Kind::Reminder), parse_when(&low[k..])) {
                    found.push(Said { title: title_of(&refs[3..k]), when, minutes: None, kind: Kind::Reminder });
                }
            }
            (found.len() == 1).then(|| found.remove(0))
        }
        ["remind", "me", ..] => {
            // remind me {when} to {what}
            let mut found = Vec::new();
            for j in 3..low.len().saturating_sub(1) {
                if low[j] != "to" {
                    continue;
                }
                if let (true, Some(when)) = (what_ok(&refs[j + 1..], Kind::Reminder), parse_when(&low[2..j])) {
                    found.push(Said { title: title_of(&refs[j + 1..]), when, minutes: None, kind: Kind::Reminder });
                }
            }
            (found.len() == 1).then(|| found.remove(0))
        }
        ["add", ..] | ["put", ..] => {
            let joint: [&str; 3] = if low[0] == "add" { ["to", "my", "calendar"] } else { ["in", "my", "calendar"] };
            let at: Vec<usize> = (1..low.len().saturating_sub(2)).filter(|i| low[*i..*i + 3] == joint).collect();
            let [i] = at[..] else { return None };
            if !what_ok(&refs[1..i], Kind::Event) {
                return None;
            }
            let rest = &low[i + 3..];
            let for_at: Vec<usize> = (0..rest.len()).filter(|k| rest[*k] == "for").collect();
            let (when_words, minutes) = match for_at[..] {
                [] => (rest, None),
                [k] => (&rest[..k], Some(parse_duration(&rest[k + 1..])?)),
                _ => return None,
            };
            let when = parse_when(when_words)?;
            Some(Said { title: title_of(&refs[1..i]), when, minutes, kind: Kind::Event })
        }
        _ => None,
    }
}

/// The day a day-word is, and whether it is today.
fn date_of(day: Day, today: NaiveDate) -> Option<NaiveDate> {
    let ahead = |w: Weekday| (w.num_days_from_monday() + 7 - today.weekday().num_days_from_monday()) % 7;
    match day {
        Day::Today => Some(today),
        Day::Tomorrow => today.succ_opt(),
        // On a Thursday, "thursday" may be today or a week from now: not taken.
        Day::Weekday(w) => (ahead(w) != 0).then(|| today + chrono::Duration::days(ahead(w).into())),
        // On a Friday or in the two days before it, "next friday" means different things to different people.
        Day::NextWeekday(w) => (ahead(w) > 2).then(|| today + chrono::Duration::days(ahead(w).into())),
        // A date that has passed this year is next year's. One that does not exist this year (29 February), or
        // would not next year, is not moved to another day.
        Day::Date { month, day } => {
            let this = NaiveDate::from_ymd_opt(today.year(), month, day)?;
            if this >= today {
                Some(this)
            } else {
                NaiveDate::from_ymd_opt(today.year() + 1, month, day)
            }
        }
    }
}

/// The first reading of a time said as 1 to 12 that is between 07:00 and 21:59, on `date`, ahead of `now`.
fn loose_on(date: NaiveDate, hour: u32, minute: u32, now: NaiveDateTime) -> Option<NaiveDateTime> {
    [hour % 12, hour % 12 + 12]
        .into_iter()
        .filter_map(|h| NaiveTime::from_hms_opt(h, minute, 0))
        .filter(|t| *t >= NaiveTime::from_hms_opt(7, 0, 0).unwrap() && *t <= NaiveTime::from_hms_opt(21, 59, 0).unwrap())
        .map(|t| date.and_time(t))
        .find(|at| *at > now)
}

/// Where the sentence's time is, or `None` when it is not one moment that exists and is ahead.
fn place(when: When, kind: Kind, world: &dyn World) -> Option<Slot> {
    let now = world.now();
    let today = now.date();
    let one = |at: NaiveDateTime| (world.zone(at) == Zone::One).then_some(at);
    match when {
        When::In(minutes) => {
            let from = now.with_second(0)?.with_nanosecond(0)?;
            one(from)?;
            one(world.after(from, minutes)?).map(Slot::Time)
        }
        When::At { day, clock: None } => match kind {
            // A day with no time is not a reminder.
            Kind::Reminder => None,
            Kind::Event => date_of(day?, today).map(Slot::AllDay),
        },
        When::At { day, clock: Some(clock) } => {
            let dates: Vec<NaiveDate> = match day {
                Some(d) => vec![date_of(d, today)?],
                None => vec![today, today.succ_opt()?],
            };
            let at = dates.into_iter().find_map(|date| match clock {
                Clock::Exact(h, m) => Some(date.and_time(NaiveTime::from_hms_opt(h, m, 0)?)).filter(|at| *at > now),
                Clock::Loose(h, m) => loose_on(date, h, m, now),
            })?;
            // "at 10" at 21:30 would show tomorrow 10:00, and most people mean tonight: with no day said, a reading
            // today, ahead and nearer than the one shown (outside 07:00 to 21:59, so never shown) is not guessed past.
            if let (None, Clock::Loose(h, m)) = (day, clock) {
                let nearer = [h % 12, h % 12 + 12].into_iter().filter_map(|h| NaiveTime::from_hms_opt(h, m, 0)).map(|t| today.and_time(t)).any(|t| t > now && t < at);
                if nearer {
                    return None;
                }
            }
            one(at).map(Slot::Time)
        }
    }
}

const CLOCK: &str = "%H:%M";

/// "Tomorrow, Fri 25 December", with the year when it is not this year's.
fn day_words(date: NaiveDate, now: NaiveDate) -> String {
    let year = if date.year() == now.year() { String::new() } else { format!(" {}", date.year()) };
    let plain = format!("{}{year}", date.format("%a %-d %B"));
    if date == now {
        format!("Today, {plain}")
    } else if Some(date) == now.succ_opt() {
        format!("Tomorrow, {plain}")
    } else {
        plain
    }
}

/// "tomorrow", "today" or "Mon 28 December", for what is said after Add.
fn day_short(date: NaiveDate, now: NaiveDate) -> String {
    if date == now {
        "today".into()
    } else if Some(date) == now.succ_opt() {
        "tomorrow".into()
    } else {
        let year = if date.year() == now.year() { String::new() } else { format!(" {}", date.year()) };
        format!("{}{year}", date.format("%a %-d %B"))
    }
}

/// Whether the words are one of the sentences, found without reading the machine: the shell asks this on the UI
/// thread, so an ordinary message to a mind is not delayed by a hop. `true` is only "worth reading the machine for"
/// (the day may still turn out to be one that is not taken).
pub fn shape(words: &[Word]) -> bool {
    sentence(words).is_some()
}

/// What the sentence comes to: a line to confirm, or `None` when it is not one of these sentences.
pub fn read(words: &[Word], world: &dyn World) -> Option<Answer> {
    let said = sentence(words)?;
    let slot = place(said.when, said.kind, world)?;
    let now = world.now().date();
    let kind_name = if said.kind == Kind::Reminder { "Reminder" } else { "Event" };
    let (args, when_shown, when_done, what_it_does) = match slot {
        Slot::AllDay(date) => {
            if said.minutes.is_some() {
                // A length with no time of day to start it.
                return None;
            }
            (
                json!({ "title": said.title, "date": date.to_string(), "all_day": true }),
                format!("{}, all day", day_words(date, now)),
                format!("{} (all day)", day_short(date, now)),
                "Adds an all-day event to your calendar. It is not announced.",
            )
        }
        Slot::Time(start) => {
            let (end, lead, to) = match said.kind {
                Kind::Reminder => (start, 0, String::new()),
                Kind::Event => {
                    let end = world.after(start, said.minutes.unwrap_or(EVENT_MINUTES))?;
                    (end, EVENT_LEAD, format!("\u{2013}{}", end.format("%H:%M")))
                }
            };
            if world.zone(end) != Zone::One {
                return None;
            }
            let next_day = if end.date() != start.date() { " next day" } else { "" };
            // The Calendar app's own words (`add_event`, as `yantrik-companion`'s `calendar/via_app.rs` builds them for
            // the service's start and end): a date, a clock, an end clock (and an end date when it runs past midnight),
            // and how long before to announce it. That code is the companion's and this crate has no dependency on it, so
            // the one shape is written here and `apps/calendar`'s tests make these exact steps through the app's dispatch.
            let mut args = json!({ "title": said.title, "date": start.date().to_string(), "time": start.format(CLOCK).to_string(), "end_time": end.format(CLOCK).to_string(), "reminder_minutes": lead });
            if end.date() != start.date() {
                args["end_date"] = json!(end.date().to_string());
            }
            (
                args,
                format!("{}, {}{to}{next_day}", day_words(start.date(), now), start.format("%H:%M")),
                format!("{} {}", day_short(start.date(), now), start.format("%H:%M")),
                if said.kind == Kind::Reminder { "Adds a reminder to your calendar, announced at that time." } else { "Adds an event to your calendar, announced 10 minutes before." },
            )
        }
    };
    Some(Answer::Confirm {
        shown: format!("{} \u{b7} {when_shown} \u{b7} {kind_name}", said.title),
        detail: format!("{what_it_does} Nothing is written until you press Add."),
        done: format!("Added: {}, {when_done}.", said.title),
        steps: vec![step("calendar", "add_event", args)],
        // Exactly the event that was made, by the id the calendar answers with (`lane::made_event`).
        undo: vec![step("calendar", "delete_made_event", json!({ "from": MADE }))],
    })
}
