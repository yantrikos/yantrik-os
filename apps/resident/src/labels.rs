//! Names at their knots: small text under each knot in the picture, title over time, only for the knots the eye is near
//! enough to, never one over another (the nearer to the eye wins). Where a knot is comes from the river's own lens.

use yantrik_river::{project, Day, Eye, Trip};

/// A knot is named only when it is within this many minutes of the eye.
pub const REACH_MINUTES: f32 = 75.0;
/// At most this many names are on the water.
pub const MOST: usize = 8;
/// The room a name takes, as a fraction of the picture: a character, and a name and its time together.
const CHAR_W: f32 = 0.0075;
const BOX_H: f32 = 0.075;

/// What the places and the lanterns of a trip are called, as the one who has the trip said: for each place its name and its
/// dates ("Lisbon", "9 to 13 Jan"), for each lantern its name. Nothing is made up here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TripNames {
    pub places: Vec<(String, String)>,
    /// For each place, how many more notes and files hang there than are drawn: said with it ("and 3 more").
    pub more: Vec<usize>,
    pub things: Vec<String>,
}

/// One name on the water. `x` and `y` are fractions of the picture (the middle, and the top of the text).
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub knot: usize,
    pub x: f32,
    pub y: f32,
    pub time: String,
    pub name: String,
    /// A thing that waits: shown in the warm colour.
    pub warm: bool,
}

fn clock(m: f32) -> String {
    let t = m.clamp(0.0, 1439.0) as u32;
    format!("{:02}:{:02}", t / 60, t % 60)
}

/// The names to put on a picture `size` seen by `eye`. `names` is one for each of the day's moments.
pub fn labels(day: &Day, names: &[String], size: (usize, usize), eye: Eye) -> Vec<Label> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let mut near: Vec<(usize, f32, f32, f32)> = day
        .moments
        .iter()
        .enumerate()
        .filter(|(i, m)| (m.at - eye.at).abs() <= REACH_MINUTES && names.get(*i).is_some_and(|n| !n.trim().is_empty()))
        .filter_map(|(i, m)| {
            let (x, y, z) = project(size.0, size.1, eye, m.at);
            (z >= 0.7 && x > 0.0 && x < w && y > 0.0 && y < h).then_some((i, (m.at - eye.at).abs(), x / w, y / h))
        })
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut placed: Vec<Label> = Vec::new();
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new(); // left, top, right, bottom
    for (i, _, x, y) in near {
        let name = names[i].trim().to_string();
        let half = CHAR_W * name.chars().count().max(5) as f32 / 2.0;
        let top = (y + 0.02).min(1.0 - BOX_H);
        let b = (x - half, top, x + half, top + BOX_H);
        if b.0 < 0.0 || b.2 > 1.0 || boxes.iter().any(|o| b.0 < o.2 && o.0 < b.2 && b.1 < o.3 && o.1 < b.3) {
            continue;
        }
        boxes.push(b);
        placed.push(Label { knot: i, x, y: top, time: clock(day.moments[i].at), name, warm: day.moments[i].waits });
        if placed.len() == MOST {
            break;
        }
    }
    placed
}

/// At most this many names are on a land.
pub const MOST_ON_A_LAND: usize = 14;
/// A place that is out of the picture keeps its name, at the picture's edge, while its light still reaches in: this many times its
/// own size beyond the edge.
pub const SPILL: f32 = 2.5;
/// A name stands this far (a fraction of the picture's height) under its city, and a lantern's to the right of it.
const GAP: f32 = 0.012;

/// The names to put on a picture of a trip, to be used only when the light has settled. A city has its name over its
/// dates under it; a lantern its name to the right of it. The city under the eye is named first, then the others in
/// the order of the way, then the lanterns, nearest the eye first; a name that would stand on one already put is left
/// out, and none is outside the picture.
pub fn trip_labels(trip: &Trip, names: &TripNames, size: (usize, usize), eye: Eye, t: f32) -> Vec<Label> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let looks = trip.looks(size.0, size.1, eye, t);
    let mut wanted: Vec<(usize, bool)> = Vec::new();
    let mut cities: Vec<usize> = (0..looks.cities.len()).collect();
    cities.sort_by(|a, b| looks.cities[*b].near.total_cmp(&looks.cities[*a].near).then(a.cmp(b)));
    wanted.extend(cities.into_iter().map(|i| (i, true)));
    let mut lamps: Vec<usize> = (0..looks.lamps.len()).collect();
    lamps.sort_by(|a, b| looks.lamps[*b].near.total_cmp(&looks.lamps[*a].near).then(a.cmp(b)));
    wanted.extend(lamps.into_iter().map(|k| (k, false)));
    let mut placed: Vec<Label> = Vec::new();
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
    for (i, city) in wanted {
        let (name, when, spot) = if city {
            let Some((name, when)) = names.places.get(i) else { continue };
            // What is not drawn at a place is said with the place.
            let more = names.more.get(i).copied().unwrap_or(0);
            let said = match (when.trim(), more) {
                (w, 0) => w.to_string(),
                ("", n) => format!("and {n} more"),
                (w, n) => format!("{w} · and {n} more"),
            };
            (name.trim(), said, looks.cities[i])
        } else {
            let Some(name) = names.things.get(i) else { continue };
            (name.trim(), String::new(), looks.lamps[i])
        };
        if name.is_empty() {
            continue;
        }
        let chars = name.chars().count().max(when.chars().count()).max(5) as f32;
        let (half, tall) = (CHAR_W * chars / 2.0, if when.is_empty() { BOX_H * 0.55 } else { BOX_H });
        let (x, top) = if city {
            (spot.x / w, (spot.y + spot.size * 0.4) / h + GAP)
        } else {
            (spot.x / w + 0.012 + half, spot.y / h - tall * 0.35)
        };
        let top = top.min(1.0 - tall);
        // Out of the picture a place keeps its name, moved in to the edge, until its light is out; and no name is cut: one that would
        // cross the window's edge is moved in.
        let outside = (-spot.x).max(spot.x - w).max(0.0);
        if half > 0.5 || outside > spot.size * SPILL || spot.y < 0.0 || spot.y > h {
            continue;
        }
        let x = x.clamp(half, 1.0 - half);
        let b = (x - half, top, x + half, top + tall);
        if b.1 < 0.0 || boxes.iter().any(|o| b.0 < o.2 && o.0 < b.2 && b.1 < o.3 && o.1 < b.3) {
            continue;
        }
        boxes.push(b);
        let knot = if city { i } else { looks.cities.len() + i };
        placed.push(Label { knot, x, y: top, time: when, name: name.to_string(), warm: !city && trip.thing(i).note });
        if placed.len() == MOST_ON_A_LAND {
            break;
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_river::{Kind, Moment};

    fn day(knots: &[(f32, bool)]) -> Day {
        Day { now: 600.0, flow: [0.3; 96], moments: knots.iter().map(|(at, waits)| Moment { at: *at, kind: Kind::Meeting, waits: *waits }).collect() }
    }
    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_knot_near_the_eye_is_named_under_itself_title_over_time() {
        let d = day(&[(600.0, false)]);
        let l = labels(&d, &names(&["Lunch with Priya"]), (1280, 800), Eye::on(600.0));
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].name.as_str(), l[0].time.as_str()), ("Lunch with Priya", "10:00"));
        let (px, py, _) = project(1280, 800, Eye::on(600.0), 600.0);
        assert!((l[0].x - px / 1280.0).abs() < 1e-5, "centred on the knot");
        assert!(l[0].y > py / 800.0, "under it");
        assert!(!l[0].warm);
    }

    #[test]
    fn only_knots_the_eye_is_near_enough_to() {
        let d = day(&[(600.0, false), (600.0 + REACH_MINUTES + 30.0, false), (100.0, false)]);
        let l = labels(&d, &names(&["a", "b", "c"]), (1280, 800), Eye::on(600.0));
        assert_eq!(l.iter().map(|l| l.knot).collect::<Vec<_>>(), vec![0]);
    }

    #[test]
    fn never_one_over_another_and_the_nearer_to_the_eye_wins() {
        let d = day(&[(612.0, false), (606.0, false)]);
        let l = labels(&d, &names(&["Far one", "Near one"]), (1280, 800), Eye::on(600.0));
        assert_eq!(l.len(), 1, "they would stand on each other");
        assert_eq!(l[0].knot, 1);
    }

    #[test]
    fn knots_that_wait_are_warm_and_a_name_that_is_empty_is_not_drawn() {
        let d = day(&[(600.0, true), (640.0, false)]);
        let l = labels(&d, &names(&["Send the plan", "  "]), (1280, 800), Eye::on(600.0));
        assert_eq!(l.len(), 1);
        assert!(l[0].warm);
    }

    #[test]
    fn at_most_eight_and_all_inside_the_picture() {
        let d = day(&(0..40).map(|i| (560.0 + i as f32 * 2.0, false)).collect::<Vec<_>>());
        let n: Vec<String> = (0..40).map(|i| format!("k{i}")).collect();
        let l = labels(&d, &n, (1280, 800), Eye::on(600.0));
        assert!(l.len() <= MOST);
        assert!(l.iter().all(|l| (0.0..=1.0).contains(&l.x) && (0.0..1.0).contains(&l.y)));
    }

    /// Scan the eye along a trip and call `each` with what the picture shows: the cities' spots and the names put on it.
    fn along(mut each: impl FnMut(&yantrik_river::trip::Looks, &[Label], &[&str])) {
        let trip = Trip::new(vec![2.0, 3.0, 2.0, 4.0, 1.0, 2.0], vec![]);
        let called = ["Lisbon", "Sintra", "Porto", "Coimbra", "Faro", "Braga"];
        let names = TripNames { places: called.iter().map(|n| (n.to_string(), "9 to 13 Jan".to_string())).collect(), more: vec![], things: vec![] };
        for step in 0..160 {
            let eye = Eye::on(step as f32 * 9.0);
            let looks = trip.looks(1280, 800, eye, 3.0);
            each(&looks, &trip_labels(&trip, &names, (1280, 800), eye, 3.0), &called);
        }
    }

    #[test]
    fn no_name_is_cut_at_the_windows_edge() {
        let mut named = 0;
        along(|_, labels, _| {
            for l in labels {
                let half = CHAR_W * l.name.chars().count().max(l.time.chars().count()).max(5) as f32 / 2.0;
                assert!(l.x - half >= -1e-4 && l.x + half <= 1.0 + 1e-4, "{} at {} is cut (half {half})", l.name, l.x);
                named += 1;
            }
        });
        assert!(named > 100, "{named} names were looked at");
    }

    #[test]
    fn a_place_out_of_the_picture_keeps_its_name_at_the_edge_until_its_light_is_out() {
        let (mut kept, mut gone) = (0, 0);
        along(|looks, labels, called| {
            for (i, c) in looks.cities.iter().enumerate() {
                let outside = (-c.x).max(c.x - 1280.0).max(0.0);
                let inside_high = c.y > 0.0 && c.y < 800.0;
                let named = labels.iter().any(|l| l.name == called[i]);
                if outside > c.size * SPILL + 1.0 {
                    assert!(!named, "{} is {outside} px out and its light is out", called[i]);
                    gone += 1;
                }
                if outside > 0.0 && outside < c.size * SPILL * 0.5 && inside_high && named {
                    kept += 1;
                }
            }
        });
        assert!(kept > 0, "a place that has just left the picture was named at the edge");
        assert!(gone > 0, "and one that is far out was not");
    }

    #[test]
    fn what_hangs_at_a_place_and_is_not_drawn_is_said_with_it() {
        let trip = Trip::new(vec![2.0, 3.0], vec![]);
        let names = TripNames { places: vec![("Mysore".into(), "12 to 13 Feb".into()), ("Coorg".into(), String::new())], more: vec![3, 1], things: vec![] };
        let l = trip_labels(&trip, &names, (1280, 800), Eye::on(0.0), 3.0);
        let mysore = l.iter().find(|l| l.name == "Mysore").expect("named");
        assert_eq!(mysore.time, "12 to 13 Feb · and 3 more");
        if let Some(coorg) = l.iter().find(|l| l.name == "Coorg") {
            assert_eq!(coorg.time, "and 1 more");
        }
        let none = trip_labels(&trip, &TripNames { places: names.places.clone(), more: vec![], things: vec![] }, (1280, 800), Eye::on(0.0), 3.0);
        assert_eq!(none.iter().find(|l| l.name == "Mysore").map(|l| l.time.as_str()), Some("12 to 13 Feb"));
    }
}
