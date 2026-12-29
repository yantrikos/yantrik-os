//! Questions answered at once, from this computer (#1987). Nothing is changed, so there is no Undo; each answer says
//! where it is from. What cannot be read whole, or has two readings, is the mind's.
//!
//! The sentence forms are rows of [`ASKS`], as in `lib.rs`: this file only reads.

use crate::pattern::Fit;
use crate::sum::Dec;
use crate::{Answer, Event, World};
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, NaiveTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// "what's on friday": one day of the calendar.
    Day,
    /// "what's on this week": today to Sunday.
    Week,
    /// "am i free friday at 3 pm".
    Free,
    /// "what's next".
    Next,
    /// "when is dentist": by whole title.
    When,
    /// "what time is it".
    Clock,
    /// "what's the date".
    Date,
    /// "what day is 25 december".
    DayOf,
    /// "how many days until 25 december".
    Until,
    Times,
    Over,
    Plus,
    Percent,
    PlusPercent,
}

impl Ask {
    /// A sum: it is checked against no title.
    pub fn is_sum(self) -> bool {
        matches!(self, Ask::Times | Ask::Over | Ask::Plus | Ask::Percent | Ask::PlusPercent)
    }
}

/// How each is said. The whole list: a sentence that is not one of these, said like this, is not this file's.
pub const ASKS: &[(Ask, &[&str])] = &[
    (
        Ask::Day,
        &[
            "what's on {day}",
            "what is on {day}",
            "what do i have {day}",
        ],
    ),
    (Ask::Week, &["what's on this week", "what is on this week", "what's on my calendar this week", "what is on my calendar this week"]),
    (Ask::Free, &["am i free {day} at {time}"]),
    (Ask::Next, &["what's next", "what is next"]),
    (Ask::When, &["when is {ev}"]),
    (Ask::Clock, &["what time is it"]),
    (Ask::Date, &["what's the date", "what is the date"]),
    (Ask::DayOf, &["what day is {date}"]),
    (Ask::Until, &["how many days until {date}"]),
    (Ask::Times, &["{a} * {b}"]),
    (Ask::Over, &["{a} / {b}"]),
    (Ask::Plus, &["{a} + {b}"]),
    (Ask::Percent, &["{p} of {a}"]),
    (Ask::PlusPercent, &["{a} + {p}"]),
];

const FROM_CALENDAR: &str = "From your calendar";
const FROM_CLOCK: &str = "This computer's clock";
const FROM_SUM: &str = "Worked out on this computer";

/// A day as it is said: today, tomorrow, or the weekday with its date.
fn label(date: NaiveDate, today: NaiveDate) -> String {
    if date == today {
        "Today".into()
    } else if Some(date) == today.checked_add_days(Days::new(1)) {
        "Tomorrow".into()
    } else {
        date.format("%A %-d %B").to_string()
    }
}

fn clock(t: Option<NaiveTime>) -> String {
    t.map_or("all day".into(), |t| t.format("%H:%M").to_string())
}

/// One event as a day of the week lists it.
fn week_item(e: &Event, day: NaiveDate) -> String {
    let more = if e.until > day { crate::until_words(e) } else { String::new() };
    if crate::takes_all_of(e, day) {
        return if more.is_empty() { format!("{} (all day)", e.title) } else { format!("{} (all day, until {more})", e.title) };
    }
    match (e.time, e.end) {
        (Some(_), Some(end)) if e.date < day => format!("{} (until {})", e.title, end.format("%H:%M")),
        (Some(t), _) if e.date == day && !more.is_empty() => format!("{} {} (until {more})", t.format("%H:%M"), e.title),
        (Some(t), _) if e.date == day => format!("{} {}", t.format("%H:%M"), e.title),
        _ => e.title.clone(),
    }
}

/// An event's stretch as the question about `date` says it: "Night train, 22:00 to Sun 27 December 07:00".
fn span(e: &Event, start: NaiveDateTime, end: NaiveDateTime, date: NaiveDate) -> String {
    let at = |t: NaiveDateTime| if t.date() == date { t.format("%H:%M").to_string() } else { format!("{} {}", crate::short_date(t.date()), t.format("%H:%M")) };
    if start == end {
        return format!("{}, at {}", e.title, at(start));
    }
    format!("{}, {} to {}", e.title, at(start), at(end))
}

fn tell(lines: &[String], from: &str) -> Answer {
    Answer::Tell(format!("{}\n{from}", lines.join("\n")))
}

pub fn resolve(what: Ask, fit: &Fit, said: &str, world: &dyn World) -> Answer {
    read(what, fit, said, world).unwrap_or(Answer::NotMine)
}

fn read(what: Ask, fit: &Fit, said: &str, world: &dyn World) -> Option<Answer> {
    let now = world.now();
    let today = now.date();
    Some(match what {
        Ask::Day => {
            let date = fit.day("day")?;
            let events = world.events()?;
            Answer::Tell(format!(
                "{}\n{FROM_CALENDAR}",
                crate::day_words(date, now, &events, crate::whole_state(world, date, date))?
            ))
        }
        Ask::Week => {
            let events = world.events()?;
            let to = today.checked_add_days(Days::new(6 - u64::from(today.weekday().num_days_from_monday())))?;
            let head = format!("This week, to {}:", to.format("%A %-d %B"));
            // On a Sunday the week is this one day, and it is said so.
            let first = (to == today).then(|| "Today is the last day of this week.".to_string());
            let mut days: Vec<NaiveDate> = Vec::new();
            let mut day = today;
            while day <= to {
                if events.iter().any(|e| e.is_on(day)) {
                    days.push(day);
                }
                day = day.succ_opt()?;
            }
            // Every day of the week is asked of: "nothing" needs them all read, and a listing says when it may be short.
            let state = crate::whole_state(world, today, to);
            let whole = state == crate::Whole::Yes;
            if days.is_empty() {
                // "Nothing" is said of a whole calendar only.
                if !whole {
                    return None;
                }
                let mut lines: Vec<String> = first.into_iter().collect();
                lines.push(format!("{head} nothing in your calendar."));
                return Some(tell(&lines, FROM_CALENDAR));
            }
            let mut lines: Vec<String> = first.into_iter().collect();
            lines.push(head);
            for day in days {
                let mut on: Vec<&Event> = events.iter().filter(|e| e.is_on(day)).collect();
                crate::order_on(&mut on, day);
                let each: Vec<String> = on.iter().map(|e| week_item(e, day)).collect();
                lines.push(format!("{}: {}", label(day, today), each.join(", ")));
            }
            match state {
                crate::Whole::Yes => {}
                crate::Whole::Unread => lines.push(crate::NOT_WHOLE.into()),
                crate::Whole::NotChecked => lines.push(crate::NOT_CHECKED.into()),
            }
            tell(&lines, FROM_CALENDAR)
        }
        Ask::Free => {
            let (date, at) = (fit.day("day")?, fit.time("time")?);
            let t = date.and_time(at);
            if t <= now || date > today.checked_add_days(Days::new(crate::REACH_DAYS))? {
                return None;
            }
            let events = world.events()?;
            let on: Vec<&Event> = events.iter().filter(|e| e.is_on(date)).collect();
            // An event of the day that takes all of it is said as what it is, with no yes and no no.
            let all_day: Vec<&&Event> = on.iter().filter(|e| crate::takes_all_of(e, date)).collect();
            let mut busy: Vec<String> = Vec::new();
            for e in on.iter().filter(|e| !crate::takes_all_of(e, date)) {
                let start = e.date.and_time(e.time?);
                match e.end {
                    Some(end) if start <= t && (t < end || (end == start && t == start)) => busy.push(span(e, start, end, date)),
                    Some(_) => {}
                    // How long it lasts is not known: it is busy only where it begins, and nothing else can be said.
                    None if start == t => busy.push(format!("{}, at {}", e.title, at.format("%H:%M"))),
                    None if start < t => return None,
                    None => {}
                }
            }
            let mut lines = Vec::new();
            if !busy.is_empty() {
                lines.push(format!("No: {}.", busy.join("; ")));
            }
            lines.extend(all_day.iter().map(|e| format!("{} is on all day.", e.title)));
            if lines.is_empty() {
                // A yes, and a "nothing", are said of a whole calendar only (an event that repeats may be on that day, unlisted).
                if !crate::whole_over(world, date, date) {
                    return None;
                }
                let next = on.iter().filter(|e| e.date == date).filter_map(|e| Some((e.date.and_time(e.time?), e))).filter(|(at, _)| *at > t).min_by_key(|(at, _)| *at);
                lines.push(match next {
                    Some((first, _)) => {
                        let titles: Vec<&str> = on.iter().filter(|e| e.date == date && e.time.is_some() && e.date.and_time(e.time.unwrap()) == first).map(|e| e.title.as_str()).collect();
                        format!("Yes, until {} at {}.", titles.join(" and "), first.format("%H:%M"))
                    }
                    None if on.is_empty() => format!("Yes: nothing in your calendar on {}.", date.format("%A %-d %B")),
                    None => format!("Yes: nothing more in your calendar on {}.", date.format("%A %-d %B")),
                });
            }
            tell(&lines, FROM_CALENDAR)
        }
        Ask::Next => {
            // "What's next" in a conversation with a mind in it is the mind's list of steps, as often as the calendar.
            if world.mind_has_spoken() {
                return None;
            }
            let events = world.events()?;
            let mut coming: Vec<(&Event, NaiveDateTime)> = events
                .iter()
                .filter_map(|e| Some((e, e.date.and_time(e.time?))))
                .filter(|(_, at)| *at > now)
                .collect();
            coming.sort_by_key(|(_, at)| *at);
            let (_, first) = *coming.first()?;
            // The first one in a calendar that was not read to that day is only the first that was read: an earlier one may be
            // at Google. Every day from today to it is asked of.
            if !crate::whole_over(world, today, first.date()) {
                return None;
            }
            let titles: Vec<&str> = coming
                .iter()
                .filter(|(_, at)| *at == first)
                .map(|(e, _)| e.title.as_str())
                .collect();
            Answer::Tell(format!(
                "Next: {} {} {}\n{FROM_CALENDAR}",
                label(first.date(), today),
                first.format("%H:%M"),
                titles.join(", ")
            ))
        }
        Ask::When => {
            let said = crate::words::exact(fit.text("ev"));
            let events = world.events()?;
            // Still to come, or on now: one that began before today is told if it goes on past now.
            let on_now = |e: &Event| e.date < today && e.until >= today && e.end.map_or(true, |end| end > now);
            let mut hits: Vec<&Event> = events
                .iter()
                // A title can end in the mark itself ("Dentist?"): it is the same name, and all that have it are told.
                .filter(|e| (e.date >= today || on_now(e)) && crate::words::exact(&e.title).trim_end_matches('?').trim_end() == said)
                .collect();
            if hits.is_empty() {
                return None;
            }
            hits.sort_by_key(|e| (e.date, e.time));
            let lines: Vec<String> = hits
                .iter()
                .map(|e| {
                    let from = if e.date < today { format!("since {}", e.date.format("%A %-d %B")) } else { label(e.date, today) };
                    let mut line = match e.time {
                        Some(t) => format!("{}: {from} {}", e.title, t.format("%H:%M")),
                        None => format!("{}: {from}, {}", e.title, clock(None)),
                    };
                    if e.until > e.date {
                        line.push_str(&format!(", until {}", crate::until_words(e)));
                    }
                    line
                })
                .collect();
            tell(&lines, FROM_CALENDAR)
        }
        Ask::Clock => Answer::Tell(format!(
            "It's {} on {} \u{b7} {FROM_CLOCK}",
            now.format("%H:%M"),
            now.format("%A %-d %B")
        )),
        Ask::Date => Answer::Tell(format!(
            "{} \u{b7} {FROM_CLOCK}",
            today.format("%A %-d %B %Y")
        )),
        Ask::DayOf => Answer::Tell(format!(
            "{} \u{b7} {FROM_CLOCK}",
            fit.date("date")?.format("%A %-d %B %Y")
        )),
        Ask::Until => {
            let date = fit.date("date")?;
            let n = (date - today).num_days();
            let full = date.format("%A %-d %B %Y");
            Answer::Tell(match n {
                ..=-1 => return None,
                0 => format!("That is today, {full} \u{b7} {FROM_CLOCK}"),
                1 => format!("1 day until {full} \u{b7} {FROM_CLOCK}"),
                _ => format!("{n} days until {full} \u{b7} {FROM_CLOCK}"),
            })
        }
        sum => {
            let result = match sum {
                Ask::Times => fit.dec("a")?.times(fit.dec("b")?)?,
                Ask::Plus => fit.dec("a")?.plus(fit.dec("b")?)?,
                Ask::Over => {
                    let (a, b) = (fit.dec("a")?, fit.dec("b")?);
                    // "12 / 25" is a date as often as a sum: two small whole numbers are not divided here.
                    let small = |d: Dec| d.whole().is_some_and(|n| (1..=31).contains(&n));
                    if small(a) && small(b) {
                        return None;
                    }
                    a.over(b)?
                }
                Ask::Percent => fit.dec("a")?.percent_of(fit.dec("p")?)?,
                Ask::PlusPercent => {
                    let a = fit.dec("a")?;
                    a.plus(a.percent_of(fit.dec("p")?)?)?
                }
                _ => return None,
            };
            Answer::Tell(format!("{said} = {result} \u{b7} {FROM_SUM}"))
        }
    })
}
