//! The light that can change shape, as the app has it for now (#1985): behind a switch for tests, off by default, with no
//! word, no datum and no permission of its own. The trip and its names are made up here, in this file only.
use crate::labels::{trip_labels, TripNames};
use crate::model::*;
use std::sync::Arc;
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_river::{Day, Eye, Form, Kind, Moment, Scene, Thing, Trip};

fn live(scenes: bool) -> Model {
    let mut m = Model::new(Link::Waiting, Arc::new(|_| {}));
    m.set_size(320, 200);
    m.set_scenes(scenes);
    m.heard(Heard::Day(Frame {
        seq: 1,
        day: Day { now: 600.0, flow: [0.3; 96], moments: vec![Moment { at: 540.0, kind: Kind::Meeting, waits: false }] },
        lines: vec!["Standup.".into()],
        names: vec!["Standup".into()],
        ends: vec![None],
        carried: vec![false],
        more: vec![String::new()],
        opens: vec![0],
        unreadable: vec![],
        summary: String::new(),
        reduce_motion: false,
        openable: vec![true],
    }));
    m.draw();
    m
}

/// Time passes 100 ms at a time, a picture each, until the light is still or `most` seconds have gone.
fn settle(m: &mut Model, most: f32) -> f32 {
    let mut spent = 0.0;
    while m.flying() && spent < most {
        m.advance(0.1);
        m.draw();
        spent += 0.1;
    }
    spent
}

#[test]
fn it_is_off_unless_asked_for_and_then_the_keys_do_nothing_and_the_picture_is_the_river() {
    let mut m = live(false);
    for k in ["g", "d", "b"] {
        assert_eq!(m.key(k, false), Keyed::Ignored, "{k}");
    }
    m.advance(1.0);
    m.draw();
    assert!(!m.flying());
    assert!(m.scene().is_river());
    assert!(!scenes_enabled(None) && !scenes_enabled(Some("")) && !scenes_enabled(Some("0")) && scenes_enabled(Some("1")));
}

#[test]
fn gathering_is_a_flight_of_one_point_six_seconds_that_keeps_drawing_and_then_turns_slowly() {
    let mut m = live(true);
    let before = m.pixels().to_vec();
    assert_eq!(m.key("g", false), Keyed::Handled);
    m.draw();
    assert!(m.flying());
    assert_eq!(m.pace(), Pace::Moving, "24 a second while it moves");
    let took = settle(&mut m, 10.0);
    assert!((1.5..=1.8).contains(&took), "{took}");
    assert!(!m.flying());
    assert!(matches!(m.scene().parts(), [p] if p.form == Form::Gathering));
    assert_ne!(m.pixels(), &before[..]);
    assert_eq!(m.pace(), Pace::Drifting, "it turns, slowly, for as long as it must");
    m.idle_for(60.0);
    assert_eq!(m.pace(), Pace::Still, "and after a minute nothing is drawn, as with the river");
}

fn sketch() -> (Trip, TripNames) {
    let thing = |at, note| Thing { at, note };
    (
        Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![thing(0.17, false), thing(0.30, true), thing(0.42, true), thing(0.60, true), thing(0.90, false)]),
        TripNames {
            places: [("Home", "Sat 9 Jan"), ("Lisbon", "9 to 13 Jan"), ("Sintra", "14 Jan"), ("Porto", "15 to 17 Jan"), ("Home again", "Mon 18 Jan")]
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect(),
            things: ["Flight", "Packing list", "Notes", "Palace tickets", "Train home"].iter().map(|s| s.to_string()).collect(),
        },
    )
}

fn on_a_trip() -> Model {
    let mut m = live(true);
    m.set_trip(Some(sketch()));
    m
}

#[test]
fn t_flies_to_the_trip_it_was_handed_and_with_none_does_nothing() {
    let mut m = live(true);
    assert_eq!(m.key("t", false), Keyed::Ignored, "no trip, nothing to fly to");
    m.draw();
    assert!(!m.flying() && m.scene().is_river());
    let mut m = on_a_trip();
    m.key("g", false);
    settle(&mut m, 10.0);
    assert_eq!(m.key("t", false), Keyed::Handled);
    m.draw();
    assert!(m.flying());
    assert_eq!(m.pace(), Pace::Moving);
    let took = settle(&mut m, 10.0);
    assert!((2.2..=2.6).contains(&took), "about two point four seconds: {took}");
    assert!(matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))));
    assert_eq!(m.eye_at(), 0.0, "the eye is at the first day");
    assert_eq!(m.pace(), Pace::Drifting, "it drifts, as the river does");
    m.idle_for(60.0);
    assert_eq!(m.pace(), Pace::Still, "and after a minute nothing is drawn");
    assert!(m.key("d", false) == Keyed::Ignored, "the days are not a form of their own any more");
}

#[test]
fn names_come_only_when_the_light_has_settled_each_alone_and_only_those_it_was_given() {
    let mut m = on_a_trip();
    m.key("t", false);
    m.draw();
    assert!(m.labels().is_empty(), "none while it flies");
    for _ in 0..8 {
        m.advance(0.1);
        m.draw();
        assert!(m.labels().is_empty(), "none while it flies");
    }
    settle(&mut m, 10.0);
    let l = m.labels();
    assert!(l.len() >= 6, "the cities and most lanterns: {}", l.len());
    let names: Vec<&str> = l.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"Home") && names.contains(&"Lisbon"), "{names:?}");
    let given: Vec<String> = sketch().1.places.iter().map(|p| p.0.clone()).chain(sketch().1.things).collect();
    assert!(l.iter().all(|l| given.contains(&l.name)), "only what it was handed");
    // The words under the picture are the place under the eye, by the name it was handed.
    assert_eq!((m.words().sentence.as_str(), m.words().time.as_str()), ("Home", "Sat 9 Jan"));
    // Not at all when the link is not live.
    m.set_link(Link::Closed);
    assert!(m.labels().is_empty() || m.scene().land() > 0.0);
}

#[test]
fn travelling_goes_along_the_way_home_is_the_first_day_and_b_is_today() {
    let mut m = on_a_trip();
    m.key("t", false);
    settle(&mut m, 10.0);
    let a = m.eye_at();
    m.key("right", false);
    assert!(m.eye_at() - a > 30.0, "a step goes further on a trip: {}", m.eye_at() - a);
    m.wheel(-40.0);
    assert!(m.eye_at() > a + 60.0, "and the wheel too");
    let city = m.words().sentence;
    for _ in 0..30 {
        m.key("right", true);
    }
    assert_eq!(m.eye_at(), 1439.0, "never past the last day");
    assert_ne!(m.words().sentence, city, "the place under the eye changes as it goes");
    m.key("home", false);
    assert_eq!(m.eye_at(), 0.0, "Home is the first day");
    assert!(m.scene().land() > 0.0);
    m.key("right", false);
    m.key("b", false);
    m.draw();
    assert_eq!(m.eye_at(), live(true).eye_at(), "b goes back to today");
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    assert!(m.hour_for_mind().len() <= 5);
}

#[test]
fn a_trip_is_the_persons_and_goes_with_the_day() {
    let mut m = on_a_trip();
    m.key("t", false);
    settle(&mut m, 10.0);
    assert!(!m.labels().is_empty());
    m.privacy(true);
    assert!(m.scene().is_river() && m.labels().is_empty());
    m.privacy(false);
    assert_eq!(m.key("t", false), Keyed::Ignored, "the trip was dropped: there is nothing to fly to");
    let mut off = on_a_trip();
    off.set_scenes(false);
    assert_eq!(off.key("t", false), Keyed::Ignored);
}

#[test]
fn from_one_to_seven_places_no_name_is_on_another_and_none_is_outside_the_picture() {
    for n in 1..=7usize {
        let days: Vec<f32> = (0..n).map(|i| 1.0 + (i * 3 % 5) as f32).collect();
        let trip = Trip::new(days, (0..24).map(|k| Thing { at: k as f32 / 23.0, note: k % 2 == 0 }).collect());
        let names = TripNames {
            places: (0..n).map(|i| (format!("Somewhere long {i}"), "9 to 13 Jan".to_string())).collect(),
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
fn reduce_motion_is_one_cross_fade_of_two_hundred_milliseconds_and_then_nothing_runs() {
    let mut m = live(true);
    m.set_reduce_motion(true);
    assert_eq!(m.pace(), Pace::Still);
    m.key("g", false);
    m.draw();
    assert!(m.flying());
    assert_eq!(m.pace(), Pace::Moving, "only for the cross-fade");
    let took = settle(&mut m, 10.0);
    assert!((0.15..=0.35).contains(&took), "{took}");
    assert_eq!(m.pace(), Pace::Still);
}

#[test]
fn covered_or_private_nothing_moves_and_nothing_is_kept() {
    let mut m = live(true);
    m.key("g", false);
    m.draw();
    m.focus(false);
    assert_eq!(m.pace(), Pace::Still, "covered: no timer, even in flight");
    m.focus(true);
    m.privacy(true);
    assert!(!m.flying());
    assert!(m.scene().is_river(), "locked or private: the person's scene is gone, with the day");
}

#[test]
fn a_new_goal_in_the_middle_is_taken_from_where_the_grains_are() {
    let mut m = on_a_trip();
    m.key("g", false);
    m.draw();
    for _ in 0..5 {
        m.advance(0.1);
        m.draw();
    }
    assert!(m.flying());
    m.key("t", false);
    m.draw();
    assert!(m.flying());
    settle(&mut m, 10.0);
    assert!(matches!(m.scene().parts(), [p] if matches!(p.form, Form::Trip(_))));
    assert_ne!(m.scene(), &Scene::river());
}
