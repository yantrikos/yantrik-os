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
    (Ask::Week, &["what's on this week", "what is on this week"]),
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
                crate::day_words(date, now, &events, world.calendar_whole())?
            ))
        }
        Ask::Week => {
            let events = world.events()?;
            let to = today.checked_add_days(Days::new(
                6 - u64::from(today.weekday().num_days_from_monday()),
            ))?;
            let mut days: Vec<NaiveDate> = events
                .iter()
                .map(|e| e.date)
                .filter(|d| *d >= today && *d <= to)
                .collect();
            days.sort();
            days.dedup();
            if days.is_empty() {
                return Some(Answer::Tell(format!(
                    "This week: nothing in your calendar.\n{FROM_CALENDAR}"
                )));
            }
            let mut lines = vec!["This week:".to_string()];
            for day in days {
                let mut on: Vec<&Event> = events.iter().filter(|e| e.date == day).collect();
                on.sort_by_key(|e| e.time);
                let each: Vec<String> = on
                    .iter()
                    .map(|e| {
                        e.time.map_or(format!("{} (all day)", e.title), |t| {
                            format!("{} {}", t.format("%H:%M"), e.title)
                        })
                    })
                    .collect();
                lines.push(format!("{}: {}", label(day, today), each.join(", ")));
            }
            tell(&lines, FROM_CALENDAR)
        }
        Ask::Free => {
            let (date, at) = (fit.day("day")?, fit.time("time")?);
            if date.and_time(at) <= now {
                return None;
            }
            let events = world.events()?;
            let on: Vec<&Event> = events.iter().filter(|e| e.date == date).collect();
            if on.is_empty() {
                return Some(Answer::Tell(format!(
                    "Yes: nothing in your calendar on {}.\n{FROM_CALENDAR}",
                    date.format("%A %-d %B")
                )));
            }
            // How long an event lasts is not known here, so only a day with nothing on it, or an event that starts at that very time, is answered.
            let exact: Vec<String> = on
                .iter()
                .filter(|e| e.time == Some(at))
                .map(|e| format!("{} {}", at.format("%H:%M"), e.title))
                .collect();
            if exact.is_empty() {
                return None;
            }
            Answer::Tell(format!("No: {}\n{FROM_CALENDAR}", exact.join(", ")))
        }
        Ask::Next => {
            let events = world.events()?;
            let mut coming: Vec<(&Event, NaiveDateTime)> = events
                .iter()
                .filter_map(|e| Some((e, e.date.and_time(e.time?))))
                .filter(|(_, at)| *at > now)
                .collect();
            coming.sort_by_key(|(_, at)| *at);
            let (_, first) = *coming.first()?;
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
            let mut hits: Vec<&Event> = events
                .iter()
                .filter(|e| e.date >= today && crate::words::exact(&e.title) == said)
                .collect();
            if hits.is_empty() {
                return None;
            }
            hits.sort_by_key(|e| (e.date, e.time));
            let lines: Vec<String> = hits
                .iter()
                .map(|e| match e.time {
                    Some(t) => format!(
                        "{}: {} {}",
                        e.title,
                        label(e.date, today),
                        t.format("%H:%M")
                    ),
                    None => format!("{}: {}, {}", e.title, label(e.date, today), clock(None)),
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
