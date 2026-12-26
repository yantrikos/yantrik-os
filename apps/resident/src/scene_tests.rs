//! The light that changes shape (#1985): the names on a trip never lie on one another. What asks for the changes, and how the
//! app goes there and back, is `ask_tests.rs`; the trips here are made up in this file only.
use crate::labels::{trip_labels, TripNames};
use yantrik_river::{Eye, Thing, Trip};

#[test]
fn from_one_to_seven_places_no_name_is_on_another_and_none_is_outside_the_picture() {
    for n in 1..=7usize {
        let days: Vec<f32> = (0..n).map(|i| 1.0 + (i * 3 % 5) as f32).collect();
        let trip = Trip::new(days, (0..24).map(|k| Thing { at: k as f32 / 23.0, note: k % 2 == 0 }).collect());
        let names = TripNames {
            places: (0..n).map(|i| (format!("Somewhere long {i}"), "9 to 13 Jan".to_string())).collect(),
            // Some places have more hanging at them than are drawn: said with the place, and still no name on another.
            more: (0..n).map(|i| i % 3 * 2).collect(),
            things: (0..24).map(|k| format!("Booking number {k}")).collect(),
        };
        for (w, h) in [(1280, 800), (640, 400)] {
            for along in [0.0, 0.3, 0.7, 1.0] {
                let l = trip_labels(&trip, &names, (w, h), Eye::on(along * 1439.0), 3.0);
                assert!(l.iter().filter(|l| l.knot < n).count() >= 1, "{n} places: at least the city under the eye is named");
                for a in 0..l.len() {
                    assert!((0.0..=1.0).contains(&l[a].x) && (0.0..1.0).contains(&l[a].y));
                    for b in a + 1..l.len() {
                        let box_of = |l: &crate::labels::Label| {
                            let half = 0.0075 * l.name.chars().count().max(l.time.chars().count()).max(5) as f32 / 2.0;
                            let right = l.knot >= n;
                            (l.x - half, l.y, l.x + half, l.y + if right { 0.04 } else { 0.075 })
                        };
                        let (p, q) = (box_of(&l[a]), box_of(&l[b]));
                        assert!(!(p.0 < q.2 && q.0 < p.2 && p.1 < q.3 && q.1 < p.3), "{n} places at {w}x{h}: {} is on {}", l[a].name, l[b].name);
                    }
                }
            }
        }
    }
}

#[test]
fn gathering_is_a_flight_of_about_one_point_six_seconds_and_then_turns_slowly() {
    use crate::model::{Keyed, Link, Model, Pace};
    use std::sync::Arc;
    let mut m = Model::new(Link::Waiting, Arc::new(|_| {}));
    m.set_size(320, 200);
    m.heard(yantrik_resident_wire::reader::Heard::Day(yantrik_resident_wire::reader::Frame {
        seq: 1,
        day: yantrik_river::Day { now: 600.0, flow: [0.3; 96], moments: vec![] },
        lines: vec![],
        names: vec![],
        ends: vec![],
        carried: vec![],
        more: vec![],
        opens: vec![],
        unreadable: vec![],
        summary: String::new(),
        reduce_motion: false,
        openable: vec![],
    }));
    m.draw();
    let before = m.pixels().to_vec();
    m.text("a");
    assert_eq!(m.key("enter", false), Keyed::Handled);
    m.draw();
    let mut took = 0.0;
    while m.flying() && took < 10.0 {
        m.advance(0.1);
        m.draw();
        took += 0.1;
    }
    assert!((1.5..=1.8).contains(&took), "{took}");
    assert_ne!(m.pixels(), &before[..]);
    assert_eq!(m.pace(), Pace::Moving, "still waiting for the answer: the light turns, slowly");
}
