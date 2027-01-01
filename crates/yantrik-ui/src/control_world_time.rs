//! `time_in {place, when?}`: what the clock says in another place, from the system's own time zone data (#2207).
//!
//! Told how far this clock is from UTC, a model had Tokyo and Kolkata right and Sydney an hour wrong: it forgot the summer
//! time there. So the desktop looks it up. Nothing leaves the machine, and nothing here says where the machine is.

use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone};
use serde_json::{json, Value};
use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};
use yantrik_ipc_contracts::action_kind::ActionKind;

/// As `now_line` writes the time that goes with a message.
const AS_SAID: &str = "%a %-d %b %Y, %H:%M (UTC%:z)";

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface.action(
        Action::new(
            "time_in",
            "What the clock says in another place, with its summer time, and how far it is ahead of this clock or behind it. Changes nothing. \
             `place` is a city, a state, a country with one time zone, or a zone (Asia/Tokyo). `when` is a time on this machine's clock; without it, now.",
        )
        .kind(ActionKind::Read)
        .risk("safe")
        .arg(Param::text("place").describe("Sydney, Texas, India, Europe/Berlin"))
        .arg(Param::text("when").optional().describe("YYYY-MM-DD HH:MM on this machine's clock")),
        |args| {
            let text = |name: &str| args.get(name).and_then(Value::as_str).map(str::trim).filter(|said| !said.is_empty());
            let zone = crate::installer_cities::control_zone_on_system(text("place").ok_or("time_in needs `place`, a city for example.")?)?;
            let here = text("when").map_or_else(|| Ok(Local::now()), on_this_clock)?;
            answer(&zone, here)
        },
    )
}

/// A time as this machine's clock shows it. One that the clock skips in spring is refused; of one it shows twice in autumn, the first.
fn on_this_clock(said: &str) -> Result<DateTime<Local>, String> {
    let said = said.replace('T', " ");
    let at = NaiveDateTime::parse_from_str(&said, "%Y-%m-%d %H:%M").map_err(|_| "`when` is YYYY-MM-DD HH:MM, on this machine's clock.")?;
    Local.from_local_datetime(&at).earliest().ok_or_else(|| "This machine's clock skips that time: summer time begins then.".into())
}

fn answer(zone: &str, here: DateTime<Local>) -> Result<Value, String> {
    let offset = crate::installer_cities::offset_on_system(zone, here.timestamp()).ok_or("This system could not read that time zone.")?;
    let there = here.with_timezone(&offset);
    Ok(json!({
        "there": there.format(AS_SAID).to_string(),
        "here": here.format(AS_SAID).to_string(),
        "zone": zone,
        "difference": difference(offset, *here.offset()),
    }))
}

fn difference(there: FixedOffset, here: FixedOffset) -> String {
    let minutes = (there.local_minus_utc() - here.local_minus_utc()) / 60;
    let far = match (minutes.abs() / 60, minutes.abs() % 60) {
        (0, 0) => return "the same time as here".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    };
    format!("{far} {} here", if minutes > 0 { "ahead of" } else { "behind" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(zone: &str, utc: &str) -> String {
        let at = DateTime::parse_from_rfc3339(utc).unwrap().with_timezone(&Local);
        answer(zone, at).unwrap()["there"].as_str().unwrap().to_string()
    }

    #[test]
    fn summer_time_and_half_hours_are_the_places_own() {
        for (zone, utc, said) in [
            ("Australia/Sydney", "2027-01-01T15:16:00Z", "Sat 2 Jan 2027, 02:16 (UTC+11:00)"),
            ("Australia/Sydney", "2027-07-01T15:16:00Z", "Fri 2 Jul 2027, 01:16 (UTC+10:00)"),
            ("Asia/Kolkata", "2027-01-01T15:16:00Z", "Fri 1 Jan 2027, 20:46 (UTC+05:30)"),
            ("America/New_York", "2027-01-01T15:16:00Z", "Fri 1 Jan 2027, 10:16 (UTC-05:00)"),
            ("America/New_York", "2027-07-01T15:16:00Z", "Thu 1 Jul 2027, 11:16 (UTC-04:00)"),
            ("Asia/Kathmandu", "2027-01-01T15:16:00Z", "Fri 1 Jan 2027, 21:01 (UTC+05:45)"),
            ("UTC", "2027-01-01T15:16:00Z", "Fri 1 Jan 2027, 15:16 (UTC+00:00)"),
        ] {
            assert_eq!(there(zone, utc), said, "{zone}");
        }
    }

    #[test]
    fn the_distance_is_said_in_words() {
        let at = |minutes: i32| FixedOffset::east_opt(minutes * 60).unwrap();
        assert_eq!(difference(at(660), at(-360)), "17 h ahead of here");
        assert_eq!(difference(at(330), at(60)), "4 h 30 min ahead of here");
        assert_eq!(difference(at(-300), at(30)), "5 h 30 min behind here");
        assert_eq!(difference(at(60), at(60)), "the same time as here");
    }

    #[test]
    fn a_time_that_is_none_is_refused() {
        for said in ["tomorrow", "2027-02-30 10:00", "2027-01-01"] {
            assert!(on_this_clock(said).is_err(), "{said}");
        }
        assert_eq!(on_this_clock("2027-01-01T10:00"), on_this_clock("2027-01-01 10:00"));
    }

    #[test]
    fn a_zone_that_is_not_there_is_not_taken_for_utc() {
        for zone in ["Nowhere/Atall", "../../etc/passwd"] {
            assert!(answer(zone, Local::now()).is_err(), "{zone}");
        }
    }
}
