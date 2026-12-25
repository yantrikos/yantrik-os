//! What is said at the bottom of the screen: about where the eye is. Pure, so every rule is tested alone.
//!
//! At now: what is on, else what is next, else "Nothing more today." Away from now: the nearest knot within half an
//! hour, else what lies between. The count of knots is never the sentence.

use crate::Kind;

/// What the sentence needs to know of one knot.
#[derive(Clone, Debug)]
pub struct Seen<'a> {
    pub at: f32,
    /// When it ends, for an event with hours.
    pub end: Option<f32>,
    pub kind: Kind,
    /// Its short name ("Demo for the team").
    pub name: &'a str,
    /// Its whole line.
    pub line: &'a str,
}

/// The eye is at now when it is within this many minutes of it.
pub const AT_NOW: f32 = 2.0;
/// A knot nearer the eye than this (minutes) is what the sentence is about.
pub const NEAR: f32 = 30.0;

pub fn clock(m: f32) -> String {
    let t = m.clamp(0.0, 1439.0) as u32;
    format!("{:02}:{:02}", t / 60, t % 60)
}

/// "1 hour 18 minutes", "20 minutes", "2 hours", "less than a minute".
pub fn span(minutes: f32) -> String {
    let m = minutes.max(0.0).round() as u32;
    let (h, r) = (m / 60, m % 60);
    let unit = |n: u32, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match (h, r) {
        (0, 0) => "less than a minute".into(),
        (0, r) => unit(r, "minute"),
        (h, 0) => unit(h, "hour"),
        (h, r) => format!("{} {}", unit(h, "hour"), unit(r, "minute")),
    }
}

/// The sentence for an eye at `eye` on a day whose clock reads `now`. Empty when there is nothing on record at all: the
/// caller says that in its own words.
pub fn eye_sentence(knots: &[Seen], now: f32, eye: f32) -> String {
    if knots.is_empty() {
        return String::new();
    }
    if (eye - now).abs() <= AT_NOW {
        return at_now(knots, now);
    }
    let apart = |k: &Seen| match k.end {
        Some(end) if k.at <= eye && eye <= end => 0.0,
        Some(end) => (eye - k.at).abs().min((eye - end).abs()),
        None => (eye - k.at).abs(),
    };
    if let Some(k) = knots.iter().filter(|k| apart(k) < NEAR).min_by(|a, b| apart(a).total_cmp(&apart(b))) {
        return k.line.to_string();
    }
    let from = knots.iter().map(|k| k.end.unwrap_or(k.at)).filter(|t| *t <= eye).fold(None, |m: Option<f32>, t| Some(m.map_or(t, |m| m.max(t))));
    let to = knots.iter().map(|k| k.at).filter(|t| *t > eye).fold(None, |m: Option<f32>, t| Some(m.map_or(t, |m| m.min(t))));
    let said = |t: Option<f32>| t.map_or("midnight".to_string(), clock);
    format!("Nothing between {} and {}.", said(from), said(to))
}

fn at_now(knots: &[Seen], now: f32) -> String {
    let on: Vec<&str> = knots.iter().filter(|k| k.end.is_some_and(|end| k.at <= now && now < end)).map(|k| k.name).collect();
    match on.as_slice() {
        [] => {}
        [one] => {
            let end = knots.iter().find(|k| k.name == *one && k.end.is_some_and(|e| k.at <= now && now < e)).and_then(|k| k.end).unwrap_or(now);
            return format!("{one} is on until {}.", clock(end));
        }
        [init @ .., last] => return format!("{} and {last} are on.", init.join(", ")),
    }
    let next = knots
        .iter()
        .filter(|k| k.at > now && matches!(k.kind, Kind::Meeting | Kind::Promise))
        .min_by(|a, b| a.at.total_cmp(&b.at));
    match next {
        Some(k) if k.kind == Kind::Promise => format!("{} is due in {}.", k.name, span(k.at - now)),
        Some(k) => format!("{} is in {}.", k.name, span(k.at - now)),
        None => "Nothing more today.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event<'a>(name: &'a str, line: &'a str, at: f32, end: f32) -> Seen<'a> {
        Seen { at, end: Some(end), kind: Kind::Meeting, name, line }
    }
    fn plain<'a>(kind: Kind, name: &'a str, line: &'a str, at: f32) -> Seen<'a> {
        Seen { at, end: None, kind, name, line }
    }

    #[test]
    fn spans_are_said_the_way_a_person_says_them() {
        assert_eq!(span(78.0), "1 hour 18 minutes");
        assert_eq!(span(20.0), "20 minutes");
        assert_eq!(span(1.0), "1 minute");
        assert_eq!(span(60.0), "1 hour");
        assert_eq!(span(120.0), "2 hours");
        assert_eq!(span(0.2), "less than a minute");
    }

    #[test]
    fn at_now_what_is_on() {
        let k = [event("Stand-up", "Stand-up, 09:00 to 09:30.", 540.0, 570.0)];
        assert_eq!(eye_sentence(&k, 550.0, 550.0), "Stand-up is on until 09:30.");
        let two = [event("Stand-up", "x", 540.0, 570.0), event("Review", "y", 545.0, 600.0)];
        assert_eq!(eye_sentence(&two, 550.0, 550.0), "Stand-up and Review are on.");
    }

    #[test]
    fn at_now_with_nothing_on_what_is_next_else_nothing_more() {
        let k = [event("Demo for the team", "Demo for the team, 14:00 to 15:00.", 840.0, 900.0)];
        assert_eq!(eye_sentence(&k, 762.0, 762.0), "Demo for the team is in 1 hour 18 minutes.");
        assert_eq!(eye_sentence(&k, 901.0, 901.0), "Nothing more today.");
        let p = [plain(Kind::Promise, "Send the plan", "Send the plan, due 15:00, not yet due.", 900.0)];
        assert_eq!(eye_sentence(&p, 880.0, 880.0), "Send the plan is due in 20 minutes.");
    }

    #[test]
    fn a_thing_that_was_made_is_not_what_is_next_and_is_not_on() {
        let k = [plain(Kind::Made, "Shopping list", "The note Shopping list was made.", 500.0)];
        assert_eq!(eye_sentence(&k, 600.0, 600.0), "Nothing more today.");
    }

    #[test]
    fn away_from_now_the_nearest_knot_within_half_an_hour_says_its_line() {
        let k = [event("A", "A, 10:00 to 10:30.", 600.0, 630.0), plain(Kind::Made, "n", "The note n was made.", 645.0)];
        assert_eq!(eye_sentence(&k, 900.0, 640.0), "The note n was made.");
        assert_eq!(eye_sentence(&k, 900.0, 615.0), "A, 10:00 to 10:30.");
    }

    #[test]
    fn away_from_now_with_none_near_what_lies_between() {
        let k = [event("A", "a", 780.0, 840.0), plain(Kind::Made, "n", "m", 912.0)];
        assert_eq!(eye_sentence(&k, 1000.0, 870.0), "Nothing between 14:00 and 15:12.");
        assert_eq!(eye_sentence(&k, 1000.0, 1100.0), "Nothing between 15:12 and midnight.");
        assert_eq!(eye_sentence(&k, 1000.0, 300.0), "Nothing between midnight and 13:00.");
    }

    #[test]
    fn nothing_on_record_is_left_to_the_caller() {
        assert_eq!(eye_sentence(&[], 600.0, 600.0), "");
        assert_eq!(eye_sentence(&[], 600.0, 100.0), "");
    }

    #[test]
    fn the_count_is_never_the_sentence() {
        let k = [event("A", "a", 780.0, 840.0)];
        for eye in [0.0, 300.0, 700.0, 1000.0, 1400.0] {
            let s = eye_sentence(&k, 700.0, eye);
            assert!(!s.contains("on record") && !s.chars().next().unwrap().is_ascii_digit(), "{s}");
        }
    }
}
