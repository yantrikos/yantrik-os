//! Day or night, for Automatic: by the sun where this machine knows its place, else 7 to 19 h.

use chrono::{DateTime, Datelike, Local, Timelike, Utc};

/// The sun's centre is this far from overhead when its edge touches the horizon.
const RISE: f64 = 90.833;

pub fn is_day() -> bool {
    day_at(Utc::now(), Local::now().hour(), known_place())
}

/// Whether Automatic can follow the sun here.
pub fn knows_the_sun() -> bool {
    known_place().is_some()
}

fn known_place() -> Option<(f64, f64)> {
    let place = crate::wire::settings::place();
    (place.lat != 0.0 || place.lon != 0.0).then_some((place.lat, place.lon))
}

fn day_at(now: DateTime<Utc>, local_hour: u32, place: Option<(f64, f64)>) -> bool {
    match place {
        Some((lat, lon)) => from_overhead(now, lat, lon) < RISE,
        None => (7..19).contains(&local_hour),
    }
}

/// The sun's distance from overhead, in degrees (NOAA's short form, good to a minute or two).
fn from_overhead(now: DateTime<Utc>, lat: f64, lon: f64) -> f64 {
    let minutes = f64::from(now.hour() * 60 + now.minute());
    let year = std::f64::consts::TAU / 365.0 * (f64::from(now.ordinal0()) + (minutes / 60.0 - 12.0) / 24.0);
    let ahead = 229.18
        * (0.000_075 + 0.001_868 * year.cos() - 0.032_077 * year.sin() - 0.014_615 * (2.0 * year).cos() - 0.040_849 * (2.0 * year).sin());
    let tilt = 0.006_918 - 0.399_912 * year.cos() + 0.070_257 * year.sin() - 0.006_758 * (2.0 * year).cos()
        + 0.000_907 * (2.0 * year).sin()
        - 0.002_697 * (3.0 * year).cos()
        + 0.001_48 * (3.0 * year).sin();
    let turned = ((minutes + ahead + 4.0 * lon) / 4.0 - 180.0).to_radians();
    let lat = lat.to_radians();
    (lat.sin() * tilt.sin() + lat.cos() * tilt.cos() * turned.cos()).clamp(-1.0, 1.0).acos().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32, month: u32, day: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2027, month, day, h, m, 0).unwrap()
    }

    #[test]
    fn the_sun_rises_and_sets_when_the_almanac_says() {
        // Dallas, 1 January 2027: up 7:29, down 17:31 (UTC-6).
        let dallas = Some((32.78, -96.80));
        for (time, day) in [(at(13, 20, 1, 1), false), (at(13, 40, 1, 1), true), (at(23, 20, 1, 1), true), (at(23, 45, 1, 1), false)] {
            assert_eq!(day_at(time, 0, dallas), day, "{time}");
        }
        // Tromso has no day in December and no night in June.
        let tromso = Some((69.65, 18.96));
        assert!(!day_at(at(11, 0, 12, 21), 12, tromso));
        assert!(day_at(at(23, 0, 6, 21), 1, tromso));
    }

    #[test]
    fn without_a_place_the_day_is_seven_to_nineteen() {
        for (hour, day) in [(6, false), (7, true), (18, true), (19, false)] {
            assert_eq!(day_at(at(0, 0, 1, 1), hour, None), day, "{hour}");
        }
    }
}
