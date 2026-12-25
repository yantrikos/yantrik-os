//! The light that can change shape, as the app has it for now (#1985, part 1): behind a switch for tests, off by
//! default, with no word, no datum and no permission of its own.
use crate::model::*;
use std::sync::Arc;
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_river::{Day, Form, Kind, Moment, Scene};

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

#[test]
fn days_are_only_what_today_already_holds_and_back_flows_home_to_the_river() {
    let mut m = live(true);
    m.key("d", false);
    m.draw();
    // One day, as busy as today's own flow says: no number comes from anywhere else.
    assert!(matches!(m.scene().parts(), [p] if matches!(&p.form, Form::Days(d) if d.len() == 1 && (d[0] - 0.3).abs() < 1e-4)));
    settle(&mut m, 10.0);
    m.key("b", false);
    settle(&mut m, 10.0);
    assert!(m.scene().is_river());
    // Home is the river at the same hour as before: the eye never moved.
    assert_eq!(m.eye_at(), live(true).eye_at());
    assert!(!m.flying());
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
    let mut m = live(true);
    m.key("g", false);
    m.draw();
    for _ in 0..5 {
        m.advance(0.1);
        m.draw();
    }
    assert!(m.flying());
    m.key("d", false);
    m.draw();
    assert!(m.flying());
    settle(&mut m, 10.0);
    assert!(matches!(m.scene().parts(), [p] if matches!(p.form, Form::Days(_))));
    assert_ne!(m.scene(), &Scene::river());
}
