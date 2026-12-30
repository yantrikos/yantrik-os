//! The plain question for moving a calendar event (#2166).
//!
//! The event's title, its old time, its end and whether it repeats are what the calendar says of the id, never a word of the
//! caller's. A call that is not understood whole, or an id the calendar does not know, keeps the card as it was; so does a move that
//! does more than the question could say: the calendar moves every repeat of a repeating event, never past midnight, and an event over
//! several days keeps its days.
use crate::plain_ask::{quoted, quoted_cut, whole_value, Plain};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

/// What the calendar holds of the event now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Was {
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub repeats: bool,
}

impl Was {
    /// How long it runs, in minutes, as the calendar works it out when it moves it.
    fn minutes(&self) -> i64 {
        (self.end - self.start).num_minutes().max(0)
    }

    /// An event that runs over more than its first day.
    fn several_days(&self) -> bool {
        self.end.date() > self.start.date()
    }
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
    let (mut id, mut date, mut time, mut title, mut length) = (None, None, None, None, None);
    let (mut also, mut notes): (Vec<String>, Option<String>) = (Vec::new(), None);
    for row in rows {
        let (key, _) = row.split_once(": ")?;
        let value = whole_value(row, key);
        match key {
            "id" => id = value,
            "date" => date = Some(exactly(NaiveDate::parse_from_str(value?, "%Y-%m-%d").ok(), |d| d.to_string(), value?)?),
            "time" => time = Some(exactly(NaiveTime::parse_from_str(value?, "%H:%M").ok(), |t| t.format("%H:%M").to_string(), value?)?),
            "title" => title = Some(quoted(value?)),
            "duration_min" => length = Some(i64::from(minutes(value?)?)),
            "reminder_minutes" => also.push(format!("its reminder to {} minutes before", minutes(value?)?)),
            "notes" => {
                // Whole, or not understood: a cut text is not the text the calendar will keep.
                let text = row.strip_prefix("notes: ")?;
                if text.ends_with(" characters in full)") && text.contains('…') {
                    return None;
                }
                notes = Some(quoted_notes(text));
            }
            _ => return None,
        }
    }
    if date.is_none() && time.is_none() {
        return None;
    }
    let old = was(id?)?;
    // What the calendar does besides what the question says: every repeat moves, a move never runs past midnight, an event over
    // several days keeps its days, and a new length is a change of its own. Any of them: the card as it was.
    if old.all_day && (time.is_some() || length.is_some()) || old.repeats || old.several_days() {
        return None;
    }
    let at = NaiveDateTime::new(date.unwrap_or(old.start.date()), time.unwrap_or(old.start.time()));
    if !old.all_day {
        let last_minute = at.date().and_hms_opt(23, 59, 0)?;
        if length.is_some_and(|n| n != old.minutes()) || at + Duration::minutes(old.minutes()) > last_minute {
            return None;
        }
    }
    let to = match old.all_day {
        true => day_words(at.date(), today),
        false => moment_words(at, false, today),
    };
    let name = quoted_cut(&old.title, TITLE_CHARS);
    let mut facts = String::new();
    if old.title.chars().count() > TITLE_CHARS {
        facts.push_str(&format!("The event is “{}”. ", quoted(&old.title)));
    }
    facts.push_str(&format!("It is moved from {}.", moment_words(old.start, old.all_day, today)));
    if let Some(title) = title {
        also.insert(0, format!("its title to “{title}”"));
    }
    let said_notes = match &notes {
        Some(text) if text.is_empty() => Some("removes its notes"),
        Some(_) => Some("replaces its notes"),
        None => None,
    };
    facts.push_str(&match (also.is_empty(), said_notes) {
        (true, None) => String::new(),
        (false, None) => format!(" It also changes: {}.", also.join(", ")),
        (true, Some(notes)) => format!(" It also {notes}."),
        (false, Some(notes)) => format!(" It also changes: {}, and {notes}.", also.join(", ")),
    });
    if let Some(text) = notes.filter(|text| !text.is_empty()) {
        facts.push_str(&format!("\nThe new notes are: {text}"));
    }
    Some(Plain { title: format!("Move “{name}” to {to}?"), facts })
}

/// New notes as they will stand below the question: escaped like any text of the caller's, whole.
fn quoted_notes(text: &str) -> String {
    crate::approval_wording::visible(text)
}

#[cfg(test)]
#[path = "plain_move_tests.rs"]
mod tests;
