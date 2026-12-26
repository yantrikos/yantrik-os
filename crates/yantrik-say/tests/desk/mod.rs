//! The desk the verdict tables read, shared by `tests/spoken.rs` and `examples/spoken_report.rs`.
#![allow(dead_code, unused_imports)]

use yantrik_say::heard::{clean, label, parse_row, Label, Row};
use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, World};

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

pub struct Desk;
impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some([("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files")].map(|(a, b)| (a.to_string(), b.to_string())).into())
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(["Shopping list", "Party list", "Trip", "Work"].map(String::from).into())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        Some(vec![Event::new("a", "Dentist", d(29), Some(NaiveTime::from_hms_opt(9, 0, 0).unwrap()))])
    }
    fn events_at_hand(&self) -> Option<Vec<Event>> {
        self.events()
    }
    fn calendar_whole(&self) -> bool {
        true
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
    fn muted(&self) -> Option<bool> {
        Some(false)
    }
    fn brightness(&self) -> Option<i64> {
        Some(50)
    }
    fn quiet(&self) -> Option<bool> {
        Some(false)
    }
    fn dark(&self) -> Option<bool> {
        Some(false)
    }
}

/// What the lane reads for a transcript, as a verdict.
pub fn spoken(transcript: &str) -> Answer {
    clean(transcript).map_or(Answer::NotMine, |said| answer(&said, &Desk))
}

/// A row of the collected table, labelled by what the lane makes of its transcript: the right act is the plan of
/// the typed form, a wrong act is any other plan, and anything the lane does not read is the mind's. A row with
/// no typed form (`-`) has no right act: whatever is read from it is wrong.
pub fn labelled(line: &str) -> Option<Row> {
    let mut row = parse_row(line)?;
    if row.nothing_heard() {
        return Some(row);
    }
    let got = spoken(&row.transcript);
    let want = if row.typed == "-" { Answer::NotMine } else { answer(&row.typed, &Desk) };
    row.label = label(got != Answer::NotMine, got == want);
    Some(row)
}
