//! The plain question for moving a calendar event (#2166).
//!
//! The event's title and its old time are what the calendar says of the id, never a word of the caller's.
//! A call that is not understood whole, or an id the calendar does not know, keeps the card as it was.
use crate::plain_ask::{cut_middle, quoted, whole_value, Plain};
use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime};

/// What the calendar holds of the event now.
#[derive(Clone, Debug)]
pub(super) struct Was {
    pub title: String,
    pub start: NaiveDateTime,
    pub all_day: bool,
}

/// How long a title may be inside the question before it is cut in the middle.
const TITLE_CHARS: usize = 40;

fn exactly<T>(parsed: Option<T>, shown: impl Fn(&T) -> String, text: &str) -> Option<T> {
    parsed.filter(|value| shown(value) == text)
}

fn day_words(day: NaiveDate, today: NaiveDate) -> String {
    let format = if day.year() == today.year() { "%A, %-d %B" } else { "%A, %-d %B %Y" };
    day.format(format).to_string()
}

fn moment_words(at: NaiveDateTime, all_day: bool, today: NaiveDate) -> String {
    match all_day {
        true => format!("all day on {}", day_words(at.date(), today)),
        false => format!("{} on {}", at.format("%H:%M"), day_words(at.date(), today)),
    }
}

fn minutes(value: &str) -> Option<u32> {
    exactly(value.parse::<u32>().ok().filter(|n| *n > 0), |n| n.to_string(), value)
}

pub(super) fn move_event(rows: &[String], was: &dyn Fn(&str) -> Option<Was>, today: NaiveDate) -> Option<Plain> {
    let (mut id, mut date, mut time, mut title) = (None, None, None, None);
    let mut also: Vec<String> = Vec::new();
    for row in rows {
        let (key, _) = row.split_once(": ")?;
        let value = whole_value(row, key);
        match key {
            "id" => id = value,
            "date" => date = Some(exactly(NaiveDate::parse_from_str(value?, "%Y-%m-%d").ok(), |d| d.to_string(), value?)?),
            "time" => time = Some(exactly(NaiveTime::parse_from_str(value?, "%H:%M").ok(), |t| t.format("%H:%M").to_string(), value?)?),
            "title" => title = Some(quoted(value?)),
            "duration_min" => also.push(format!("how long it runs to {} minutes", minutes(value?)?)),
            "reminder_minutes" => also.push(format!("its reminder to {} minutes before", minutes(value?)?)),
            "notes" => {
                let cut = row.ends_with(" characters in full)") && row.contains('…');
                if cut {
                    return None;
                }
                also.push("its notes".into());
            }
            _ => return None,
        }
    }
    if date.is_none() && time.is_none() {
        return None;
    }
    let old = was(id?)?;
    if old.all_day && time.is_some() {
        return None;
    }
    let at = NaiveDateTime::new(date.unwrap_or(old.start.date()), time.unwrap_or(old.start.time()));
    let to = match old.all_day {
        true => day_words(at.date(), today),
        false => moment_words(at, false, today),
    };
    let name = quoted(&cut_middle(&old.title, TITLE_CHARS));
    let mut facts = String::new();
    if old.title.chars().count() > TITLE_CHARS {
        facts.push_str(&format!("The event is “{}”. ", quoted(&old.title)));
    }
    facts.push_str(&format!("It is moved from {}.", moment_words(old.start, old.all_day, today)));
    if let Some(title) = title {
        also.insert(0, format!("its title to “{title}”"));
    }
    if !also.is_empty() {
        facts.push_str(&format!(" It also changes: {}.", also.join(", ")));
    }
    Some(Plain { title: format!("Move “{name}” to {to}?"), facts })
}

#[cfg(test)]
#[path = "plain_move_tests.rs"]
mod tests;
