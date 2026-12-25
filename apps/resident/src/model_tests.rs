use crate::model::*;
use std::sync::{Arc, Mutex};
use yantrik_resident_wire::reader::{Dropped, Frame, Heard};
use yantrik_river::{Day, Kind, Moment};

fn frame(seq: u64, now: f32, knots: &[(f32, Kind, bool, &str)]) -> Frame {
    Frame {
        seq,
        day: Day { now, flow: [0.3; 96], moments: knots.iter().map(|k| Moment { at: k.0, kind: k.1, waits: k.2 }).collect() },
        lines: knots.iter().map(|k| k.3.to_string()).collect(),
        names: knots.iter().map(|k| k.3.split(',').next().unwrap_or("").to_string()).collect(),
        ends: vec![None; knots.len()],
        carried: vec![false; knots.len()],
        more: vec![String::new(); knots.len()],
        opens: (0..knots.len() as u32).collect(),
        unreadable: vec![],
        summary: format!("{} on record for today.", knots.len()),
        reduce_motion: false,
        openable: vec![true; knots.len()],
    }
}

fn model() -> (Model, Arc<Mutex<Vec<String>>>) {
    let said = Arc::new(Mutex::new(vec![]));
    let sink = said.clone();
    (Model::new(Link::Waiting, Arc::new(move |l: String| sink.lock().unwrap().push(l))), said)
}

fn live() -> (Model, Arc<Mutex<Vec<String>>>) {
    let (mut m, said) = model();
    m.heard(Heard::Day(frame(5, 600.0, &[(540.0, Kind::Meeting, false, "Standup, 09:00 to 09:15."), (700.0, Kind::Made, false, "11:40. Added the dentist")])));
    (m, said)
}

#[test]
fn it_opens_at_now_and_home_goes_back_to_now() {
    let (mut m, _) = live();
    assert_eq!(m.eye_at(), 600.0);
    m.key("left", false);
    assert!(m.eye_at() < 600.0);
    m.key("home", false);
    assert_eq!(m.eye_at(), 600.0);
}

#[test]
fn a_new_day_does_not_move_the_eye_the_person_moved() {
    let (mut m, _) = live();
    m.key("left", true);
    let at = m.eye_at();
    m.heard(Heard::Day(frame(6, 640.0, &[])));
    assert_eq!(m.eye_at(), at);
}

#[test]
fn wheel_keys_and_a_drag_travel_and_stay_inside_the_day() {
    let (mut m, _) = live();
    m.wheel(-40.0);
    let a = m.eye_at();
    assert_ne!(a, 600.0);
    m.key("right", false);
    assert!(m.eye_at() > a);
    m.key("right", true);
    let b = m.eye_at();
    m.press(300.0, 300.0);
    m.moved(200.0, 300.0);
    assert!(m.eye_at() > b, "dragging left carries the day to the left, so the eye goes later");
    m.release(200.0, 300.0);
    for _ in 0..100 {
        m.key("left", true);
    }
    assert_eq!(m.eye_at(), 0.0);
    for _ in 0..100 {
        m.key("right", true);
    }
    assert_eq!(m.eye_at(), 1439.0);
}

#[test]
fn enter_comes_closer_to_the_knot_under_the_eye_and_shows_its_line_and_the_button_opens_it() {
    let (mut m, said) = live();
    m.eye_to(545.0);
    m.key("enter", false);
    assert_eq!(m.selected(), Some(0));
    assert_eq!(m.eye_at(), 540.0, "it goes to the knot");
    assert!(m.target_distance() < Model::FAR);
    assert_eq!(m.words().sentence, "Standup, 09:00 to 09:15.");
    assert_eq!(m.words().time, "09:00");
    assert!(m.can_open());
    m.open();
    assert_eq!(said.lock().unwrap().as_slice(), ["open 5 0\n"]);
}

#[test]
fn enter_with_no_knot_near_does_nothing_and_the_button_is_not_offered() {
    let (mut m, said) = live();
    m.eye_to(100.0);
    m.key("enter", false);
    assert_eq!(m.selected(), None);
    assert!(!m.can_open());
    m.open();
    assert!(said.lock().unwrap().is_empty());
}

#[test]
fn a_click_on_a_knot_selects_it_and_a_drag_that_ends_over_one_does_not() {
    let (mut m, _) = live();
    m.set_size(1280, 800);
    let (x, y, _) = yantrik_river::project(1280, 800, m.eye(), 700.0);
    m.press(x, y);
    m.release(x, y);
    assert_eq!(m.selected(), Some(1));
    m.key("home", false);
    assert_eq!(m.selected(), None, "home lets go of it");
    m.press(x, y);
    m.moved(x + 60.0, y);
    m.release(x + 60.0, y);
    assert_eq!(m.selected(), None);
}

#[test]
fn a_click_on_nothing_lets_go_of_the_knot() {
    let (mut m, _) = live();
    m.set_size(1280, 800);
    m.select(0);
    m.press(5.0, 790.0);
    m.release(5.0, 790.0);
    assert_eq!(m.selected(), None);
}

#[test]
fn the_list_is_the_same_knots_and_choosing_one_is_selecting_it() {
    let (mut m, _) = live();
    let list = m.list();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0], ("09:00".to_string(), "Standup, 09:00 to 09:15.".to_string()));
    m.select(1);
    assert_eq!(m.selected(), Some(1));
    assert_eq!(m.eye_at(), 700.0);
    m.select(9);
    assert_eq!(m.selected(), Some(1), "a place that is not in the list does nothing");
}

#[test]
fn with_nothing_selected_the_sentence_is_the_nearest_record_or_the_summary() {
    let (mut m, _) = live();
    m.eye_to(545.0);
    assert_eq!(m.words().sentence, "Standup, 09:00 to 09:15.");
    assert_eq!(m.words().time, "09:05");
    m.eye_to(100.0);
    assert_eq!(m.words().sentence, "Nothing between midnight and 09:00.", "what lies between, never the count");
}

#[test]
fn an_empty_day_says_so_from_the_summary_it_was_given() {
    let (mut m, _) = model();
    let mut f = frame(1, 600.0, &[]);
    f.summary = "Nothing on record for today yet.".into();
    m.heard(Heard::Day(f));
    assert_eq!(m.words().sentence, "Nothing on record for today yet.");
    assert!(m.list().is_empty());
}

#[test]
fn private_mode_draws_the_empty_river_and_says_why_and_keeps_nothing() {
    let (mut m, _) = live();
    m.select(0);
    m.heard(Heard::Private);
    assert_eq!(m.link(), Link::Private);
    assert!(m.day().moments.is_empty() && m.day().flow.iter().all(|f| *f == 0.0));
    assert!(m.list().is_empty() && m.selected().is_none());
    assert_eq!(m.words().sentence, "Private mode is on. Nothing of your day is shown.");
    assert!(!m.can_open());
    m.heard(Heard::Day(frame(9, 600.0, &[(1.0, Kind::Made, false, "x")])));
    assert_eq!(m.link(), Link::Private, "no day after private until the shell says live");
    m.heard(Heard::Live);
    m.heard(Heard::Day(frame(10, 600.0, &[(1.0, Kind::Made, false, "x")])));
    assert_eq!(m.link(), Link::Live);
}

#[test]
fn a_closed_pipe_keeps_the_last_picture_and_says_when_it_was() {
    let (mut m, said) = live();
    m.select(0);
    m.heard(Heard::Closed);
    assert_eq!(m.link(), Link::Closed);
    assert_eq!(m.words().sentence, "This is how it was at 10:00.");
    assert_eq!(m.day().moments.len(), 2, "the last picture stays");
    assert!(!m.can_open(), "nobody to ask");
    m.open();
    assert!(said.lock().unwrap().is_empty());
}

#[test]
fn a_pipe_that_closed_before_any_day_says_so() {
    let (mut m, _) = model();
    m.heard(Heard::Closed);
    assert_eq!(m.words().sentence, "The desktop closed the connection before it sent your day.");
}

#[test]
fn without_a_pipe_it_says_to_open_it_from_the_launcher_and_shows_nothing() {
    let (mut m, said) = model();
    m.set_link(Link::NoPipe);
    assert_eq!(m.words().sentence, "Open Resident from the launcher.");
    assert!(!m.draws_a_river());
    m.key("enter", false);
    m.open();
    assert!(said.lock().unwrap().is_empty());
}

#[test]
fn a_line_that_was_dropped_is_said_not_hidden_and_is_cleared_by_the_next_good_one() {
    let (mut m, _) = live();
    m.heard(Heard::Dropped(Dropped::TooLong));
    assert_eq!(m.notice(), Dropped::TooLong.words());
    m.heard(Heard::Day(frame(6, 601.0, &[])));
    assert_eq!(m.notice(), "");
}

#[test]
fn what_could_not_be_read_is_said_under_the_picture() {
    let (mut m, _) = model();
    let mut f = frame(1, 600.0, &[]);
    f.unreadable = vec!["I cannot read your calendar just now.".into()];
    m.heard(Heard::Day(f));
    assert_eq!(m.notice(), "I cannot read your calendar just now.");
}

#[test]
fn it_never_draws_a_river_it_was_not_given() {
    let (m, _) = model();
    assert!(m.day().moments.is_empty());
    assert!(m.day().flow.iter().all(|f| *f == 0.0), "a thin, dark river until a record says otherwise");
}

#[test]
fn escape_leaves_at_once_from_any_state_and_super_does_not() {
    for link in [Link::Waiting, Link::NoPipe, Link::Live, Link::Private, Link::Closed] {
        let (mut m, _) = live();
        m.set_link(link);
        assert_eq!(m.key("super", false), Keyed::Ignored, "Super+L and the voice key begin with it: {link:?}");
        assert_eq!(m.key("escape", false), Keyed::Leave, "{link:?}");
    }
}

// ── round 5: what the walk on a real screen showed ──

#[test]
fn travelling_leaves_the_chosen_knot_so_the_clock_is_where_the_eye_is() {
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(1, 600.0, &[(480.0, Kind::Meeting, false, "Plants, 08:00 to 09:00.")])));
    m.select(0);
    assert_eq!(m.words().time, "08:00");
    m.wheel(-160.0);
    assert_eq!((m.selected(), m.words().time.as_str()), (None, "10:00"));
    assert!(!m.can_open());
}

#[test]
fn an_eye_that_rests_on_now_goes_with_it_and_one_that_was_moved_stays() {
    let knots = [(480.0, Kind::Meeting, false, "Plants, 08:00 to 09:00.")];
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(1, 600.0, &knots)));
    m.heard(Heard::Day(frame(2, 612.0, &knots)));
    assert_eq!((m.words().time.as_str(), m.words().at_now), ("10:12", true));
    m.key("right", false);
    m.heard(Heard::Day(frame(3, 620.0, &knots)));
    assert_eq!(m.words().time, "10:27", "the person moved it");
    m.key("home", false);
    m.heard(Heard::Day(frame(4, 640.0, &knots)));
    assert_eq!(m.words().time, "10:40");
}

#[test]
fn a_new_day_never_puts_another_knot_under_the_open_button() {
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(1, 600.0, &[(700.0, Kind::Meeting, false, "Lunch, 11:40 to 12:40.")])));
    m.select(0);
    m.heard(Heard::Day(frame(2, 601.0, &[(650.0, Kind::Meeting, false, "Dentist, 10:50 to 11:00."), (700.0, Kind::Meeting, false, "Lunch, 11:40 to 12:40.")])));
    assert_eq!((m.selected(), m.words().sentence.as_str()), (Some(1), "Lunch, 11:40 to 12:40."));
    m.heard(Heard::Day(frame(3, 602.0, &[(650.0, Kind::Meeting, false, "Dentist, 10:50 to 11:00.")])));
    assert_eq!(m.selected(), None, "it is gone: nothing is chosen for the person");
}

#[test]
fn a_chosen_promise_never_becomes_the_event_of_the_same_name_and_time() {
    let event = (800.0, Kind::Meeting, false, "Call mum, 13:20 to 13:30.");
    let promise = (800.0, Kind::Promise, false, "Call mum, due 13:20, not yet due.");
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(1, 600.0, &[event, promise])));
    m.select(1);
    m.heard(Heard::Day(frame(2, 601.0, &[event, promise])));
    assert_eq!(m.selected(), Some(1));
    m.heard(Heard::Day(frame(3, 602.0, &[event])));
    assert_eq!(m.selected(), None);
    // Two events of one name and time: only the same line is the same event.
    let longer = (800.0, Kind::Meeting, false, "Call mum, 13:20 to 14:00.");
    m.heard(Heard::Day(frame(4, 603.0, &[event, longer])));
    m.select(1);
    m.heard(Heard::Day(frame(5, 604.0, &[event, longer])));
    assert_eq!(m.selected(), Some(1));
}

#[test]
fn a_mind_is_told_no_hour_under_private_mode_not_even_that_of_a_chosen_event() {
    for own_signal in [false, true] {
        let (mut m, _) = model();
        m.heard(Heard::Day(frame(1, 600.0, &[(900.0, Kind::Meeting, false, "Clinic, 15:00 to 15:30.")])));
        m.select(0);
        if own_signal {
            m.privacy(true);
        } else {
            m.heard(Heard::Private);
        }
        assert_eq!(m.hour_for_mind(), "");
    }
}

#[test]
fn under_private_mode_no_hour_is_said() {
    let (mut m, _) = model();
    m.heard(Heard::Private);
    assert_eq!(m.words().time, "", "00:00 would be a wrong clock");
}

// ── pace ──

#[test]
fn it_drifts_at_ten_moves_at_24_only_while_the_person_travels_and_stands_still_after_a_minute() {
    let (mut m, _) = live();
    assert_eq!(m.pace(), Pace::Drifting, "opened and left alone: it only drifts");
    assert_eq!(Pace::Drifting.period_ms(), Some(100));
    m.key("left", false);
    assert_eq!(m.pace(), Pace::Moving, "a step is travelling");
    assert_eq!(Pace::Moving.period_ms(), Some(1000 / 24));
    m.idle_for(1.1);
    assert_eq!(m.pace(), Pace::Drifting, "and a moment after the last step it drifts again");
    m.idle_for(58.0);
    assert_eq!(m.pace(), Pace::Drifting);
    m.idle_for(1.0);
    assert_eq!(m.pace(), Pace::Still);
    assert_eq!(Pace::Still.period_ms(), None, "no timer at all");
}

#[test]
fn a_knot_coming_closer_is_moving_until_it_arrives() {
    let (mut m, _) = live();
    m.select(0);
    m.idle_for(5.0);
    assert_eq!(m.pace(), Pace::Moving, "the eye is still easing in");
    for _ in 0..200 {
        m.advance(0.05);
    }
    assert_eq!(m.pace(), Pace::Drifting, "arrived: it drifts");
}

#[test]
fn the_words_follow_the_eye_at_now_what_is_on_else_next_else_nothing_more() {
    let (mut m, _) = model();
    let mut f = frame(1, 600.0, &[(840.0, Kind::Meeting, false, "Demo for the team, 14:00 to 15:00.")]);
    f.ends = vec![Some(900.0)];
    m.heard(Heard::Day(f));
    let w = m.words();
    assert_eq!(w.sentence, "Demo for the team is in 4 hours.");
    assert!(w.at_now, "back at now the clock is gold");
    m.eye_to(300.0);
    let w = m.words();
    assert_eq!(w.sentence, "Nothing between midnight and 14:00.");
    assert!(!w.at_now);
    assert_eq!(w.time, "05:00", "the hour under the eye rolls with it");
    m.eye_to(1000.0);
    assert_eq!(m.words().sentence, "Nothing between 15:00 and midnight.");
    m.home();
    m.heard(Heard::Day({
        let mut g = frame(2, 901.0, &[(840.0, Kind::Meeting, false, "Demo for the team, 14:00 to 15:00.")]);
        g.ends = vec![Some(900.0)];
        g
    }));
    m.home();
    assert_eq!(m.words().sentence, "Nothing more today.");
}

#[test]
fn a_chosen_knot_with_several_names_each_when_chosen() {
    let (mut m, _) = model();
    let mut f = frame(1, 600.0, &[(540.0, Kind::Made, false, "Three things were added to your calendar.")]);
    f.more = vec!["A, B and C.".into()];
    m.heard(Heard::Day(f));
    m.eye_to(540.0);
    assert_eq!(m.words().sentence, "Three things were added to your calendar.", "not chosen: the line only");
    m.select(0);
    assert_eq!(m.words().sentence, "Three things were added to your calendar. A, B and C.");
}

#[test]
fn names_stand_at_their_knots_and_only_while_the_day_is_live() {
    let (mut m, _) = live();
    m.eye_to(540.0);
    let l = m.labels();
    assert_eq!(l.len(), 1);
    assert_eq!((l[0].name.as_str(), l[0].time.as_str()), ("Standup", "09:00"));
    m.heard(Heard::Private);
    assert!(m.labels().is_empty(), "nothing of the day on the water under Private mode");
}

#[test]
fn a_touch_wakes_it() {
    let (mut m, _) = live();
    m.idle_for(500.0);
    assert_eq!(m.pace(), Pace::Still);
    m.key("left", false);
    assert_eq!(m.pace(), Pace::Moving);
    m.idle_for(500.0);
    m.wheel(3.0);
    assert_eq!(m.pace(), Pace::Moving);
}

#[test]
fn nothing_runs_when_it_is_covered_or_the_pipe_is_gone() {
    let (mut m, _) = live();
    m.focus(false);
    assert_eq!(m.pace(), Pace::Still, "covered, on another workspace");
    m.focus(true);
    assert_eq!(m.pace(), Pace::Drifting);
    m.heard(Heard::Closed);
    assert_eq!(m.pace(), Pace::Still, "a closed pipe is a still picture");
    let (mut n, _) = model();
    n.set_link(Link::NoPipe);
    assert_eq!(n.pace(), Pace::Still);
}

#[test]
fn reduce_motion_is_one_still_picture_moved_only_by_the_person() {
    let (mut m, _) = live();
    m.set_reduce_motion(true);
    assert_eq!(m.pace(), Pace::Still);
    m.key("left", false);
    assert_eq!(m.pace(), Pace::Still, "a touch moves the picture, it does not start the flow");
    assert!(m.wants_draw(), "but the picture is drawn once for it");
    let t = m.seconds();
    m.advance(1.0);
    assert_eq!(m.seconds(), t, "the flow does not run");
}

#[test]
fn the_flow_advances_only_while_it_moves() {
    let (mut m, _) = live();
    let t = m.seconds();
    m.advance(0.5);
    assert!((m.seconds() - t - 0.5).abs() < 1e-6);
}

#[test]
fn coming_closer_is_eased_and_a_reduce_motion_person_gets_it_at_once() {
    let (mut m, _) = live();
    m.select(0);
    let d0 = m.eye().distance;
    m.advance(0.1);
    let d1 = m.eye().distance;
    assert!(d1 < d0, "it comes closer a little at a time");
    for _ in 0..100 {
        m.advance(0.1);
    }
    assert!((m.eye().distance - m.target_distance()).abs() < 0.01);
    let (mut r, _) = live();
    r.set_reduce_motion(true);
    r.select(0);
    assert_eq!(r.eye().distance, r.target_distance());
}

#[test]
fn a_slow_machine_uses_fewer_grains_by_itself_and_a_fast_one_keeps_them() {
    let mut g = Grains::new(60_000);
    for _ in 0..30 {
        assert_eq!(g.after_draw(10.0), None, "fast: nothing changes");
    }
    let mut slow = Grains::new(60_000);
    let mut now = 60_000;
    let mut cuts = 0;
    for _ in 0..200 {
        // The time a frame takes goes with the grains: 0.8 ms per thousand.
        let ms = now as f32 / 1000.0 * 0.8;
        if let Some(n) = slow.after_draw(ms) {
            assert!(n < now);
            now = n;
            cuts += 1;
        }
    }
    assert!(cuts > 0 && now >= Grains::LEAST);
    assert!(now as f32 / 1000.0 * 0.8 <= Grains::BUDGET_MS * 1.3, "it settles inside the budget: {now}");
}

#[test]
fn the_picture_is_drawn_at_the_window_up_to_1280_by_800_with_the_same_shape() {
    assert_eq!(draw_size(1000, 600), (1000, 600));
    assert_eq!(draw_size(2560, 1600), (1280, 800));
    assert_eq!(draw_size(3840, 1080), (1280, 360));
    assert_eq!(draw_size(1920, 1200), (1280, 800));
    assert_eq!(draw_size(0, 0), (16, 16), "never an empty picture");
    assert_eq!(draw_size(1, 5000).0, 16);
}

#[test]
fn the_flow_and_the_picture_follow_the_day_and_never_the_drawing_of_one_that_was_not_given() {
    let (mut m, _) = model();
    m.set_size(320, 200);
    m.heard(Heard::Day(frame(1, 600.0, &[])));
    assert!(m.draw(), "a day that arrived is drawn");
    assert_eq!(m.pixels().len(), 320 * 200 * 4);
    assert!(!m.wants_draw(), "and then it is still");
}

#[test]
fn the_screen_reader_gets_the_same_words_as_the_eye() {
    let (mut m, _) = live();
    m.select(0);
    assert_eq!(m.spoken(), "09:00. Standup, 09:00 to 09:15.");
}

#[test]
fn reduce_motion_comes_from_the_shell_with_the_day() {
    let (mut m, _) = model();
    let mut f = frame(1, 600.0, &[]);
    f.reduce_motion = true;
    m.heard(Heard::Day(f));
    assert!(m.reduce_motion());
    assert_eq!(m.pace(), Pace::Still);
    m.heard(Heard::Day(frame(2, 601.0, &[])));
    assert!(!m.reduce_motion(), "and the next day says it is off");
}

#[test]
fn grains_follow_the_picture_so_a_small_window_draws_few() {
    assert_eq!(grains_for((1280, 800)), 20_000, "20,000 grains at 1280 by 800");
    assert!(grains_for((320, 200)) < 4_000);
    assert_eq!(grains_for((1, 1)), 500);
    assert_eq!(grains_for((4000, 4000)), 20_000);
}

#[test]
fn the_button_is_offered_only_for_a_knot_the_shell_can_open() {
    let (mut m, said) = model();
    let mut f = frame(5, 600.0, &[(540.0, Kind::Meeting, false, "Standup"), (560.0, Kind::Made, false, "A made thing")]);
    f.openable = vec![true, false];
    m.heard(Heard::Day(f));
    m.select(0);
    assert!(m.can_open());
    m.select(1);
    assert!(!m.can_open());
    m.open();
    assert!(said.lock().unwrap().is_empty());
}

#[test]
fn what_it_says_back_is_at_most_five_lines_a_second() {
    let (mut m, said) = live();
    m.select(0);
    for _ in 0..12 {
        m.open();
    }
    assert_eq!(said.lock().unwrap().len(), 5, "more are dropped");
}

#[test]
fn a_day_after_private_is_not_taken_until_live() {
    let (mut m, _) = live();
    m.heard(Heard::Private);
    m.heard(Heard::Day(frame(6, 700.0, &[(540.0, Kind::Meeting, false, "Therapy")])));
    assert_eq!(m.link(), Link::Private);
    assert!(m.list().is_empty() && m.day().moments.is_empty());
    m.heard(Heard::Live);
    assert!(m.list().is_empty(), "live carries no day");
    m.heard(Heard::Day(frame(7, 700.0, &[(540.0, Kind::Meeting, false, "Therapy")])));
    assert_eq!(m.link(), Link::Live);
    assert_eq!(m.list().len(), 1);
}

#[test]
fn the_hour_a_mind_is_told_is_never_an_events_own_time() {
    let (mut m, _) = live();
    assert_eq!(m.hour_for_mind(), "10:00", "the eye at now is in no knot's hour: only the hour");
    m.select(0);
    assert_eq!(m.hour_for_mind(), "", "on a knot: no hour at all");
    m.home();
    m.eye_to(300.0);
    assert_eq!(m.hour_for_mind(), "05:00", "an hour with no knot in it is only the hour, never the minute");
    m.eye_to(545.0);
    assert_eq!(m.hour_for_mind(), "", "an hour that has an event in it is not said");
}

#[test]
fn a_part_of_the_window_gaining_or_losing_the_keyboard_counts_inside_and_a_key_proves_it() {
    let (mut m, _) = live();
    assert_eq!(m.pace(), Pace::Drifting, "before any word about focus, it is as it was");
    m.focus(true);
    m.focus(false);
    m.focus(true);
    assert_eq!(m.pace(), Pace::Drifting);
    m.focus(false);
    assert_eq!(m.pace(), Pace::Still);
    m.key("left", false);
    assert_eq!(m.pace(), Pace::Moving, "a key can only come to a window that has the keyboard");
}

// ── round 3, C2 and C3: the app's own word that Private mode is on ──

#[test]
fn while_its_own_signal_says_private_it_takes_no_day_and_the_shell_cannot_undo_that() {
    let (mut m, _) = live();
    m.privacy(true);
    assert_eq!(m.link(), Link::Private);
    assert!(m.day().moments.is_empty() && m.list().is_empty());
    m.heard(Heard::Day(frame(6, 700.0, &[(540.0, Kind::Meeting, false, "Therapy")])));
    assert_eq!(m.link(), Link::Private, "a day came while the app itself says Private mode is on");
    assert!(m.day().moments.is_empty() && m.list().is_empty() && m.words().sentence.contains("Private mode"));
    m.heard(Heard::Live);
    m.heard(Heard::Day(frame(7, 700.0, &[(540.0, Kind::Meeting, false, "Therapy")])));
    assert_eq!(m.link(), Link::Private, "even the shell's `live` does not outvote the app's own signal");
    assert!(m.day().moments.is_empty());
}

#[test]
fn private_on_and_off_within_a_blink_does_not_leave_it_on_private_mode_is_on() {
    // The shell looks every five seconds: it never saw it. Only the app's own signal came, on and then off.
    let (mut m, _) = live();
    m.privacy(true);
    m.privacy(false);
    assert_ne!(m.link(), Link::Private, "it falls back to its own signal");
    assert_eq!(m.link(), Link::Waiting, "and waits for the desktop to send the day again");
    assert_eq!(m.words().sentence, "Waiting for the desktop to send your day.");
    m.heard(Heard::Day(frame(8, 700.0, &[(540.0, Kind::Meeting, false, "Standup")])));
    assert_eq!(m.link(), Link::Live);
}

#[test]
fn when_the_shell_said_private_the_end_is_its_live_and_the_apps_own_signal_alone_does_not_end_it() {
    let (mut m, _) = live();
    m.heard(Heard::Private);
    m.privacy(true);
    m.privacy(false);
    assert_eq!(m.link(), Link::Private, "the shell has not said live");
    m.heard(Heard::Live);
    assert_eq!(m.link(), Link::Waiting);
}

#[test]
fn the_eye_never_reads_nothing_inside_the_hours_of_an_event_that_began_yesterday() {
    let (mut m, _) = model();
    let mut f = frame(5, 600.0, &[(0.0, Kind::Meeting, false, "Night shift, began before today, until 14:00.")]);
    f.names = vec!["Night shift".into()];
    f.ends = vec![Some(840.0)];
    f.carried = vec![true];
    m.heard(Heard::Day(f));
    assert_eq!(m.words().sentence, "Night shift, until 14:00.");
}

#[test]
fn the_eye_says_an_all_day_event_a_waiting_promise_and_a_calendar_it_could_not_read() {
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(5, 600.0, &[(0.0, Kind::Meeting, false, "Offsite, all day.")])));
    assert_eq!(m.words().sentence, "Offsite, all day.");
    m.heard(Heard::Day(frame(6, 600.0, &[(500.0, Kind::Promise, true, "Send the plan, due 08:20, still waiting.")])));
    assert_eq!(m.words().sentence, "Still waiting: Send the plan.");
    let mut f = frame(7, 600.0, &[]);
    f.unreadable = vec![yantrik_river::record::CALENDAR_UNREADABLE.to_string()];
    m.heard(Heard::Day(f));
    assert_eq!(m.words().sentence, "Your calendar could not be read.");
    let mut f = frame(8, 600.0, &[(500.0, Kind::Made, false, "The note \"n\" was made.")]);
    f.unreadable = vec!["One event could not be read.".to_string()];
    m.heard(Heard::Day(f));
    assert_eq!(m.words().sentence, "Part of your day could not be read.");
}

#[test]
fn private_on_and_off_after_the_pipe_closed_is_still_a_closed_pipe_not_a_wait() {
    let (mut m, _) = live();
    m.heard(Heard::Closed);
    m.privacy(true);
    assert_eq!(m.link(), Link::Private);
    m.privacy(false);
    assert_eq!(m.link(), Link::Closed);
    assert_ne!(m.words().sentence, "Waiting for the desktop to send your day.");
    assert_eq!(m.words().sentence, "The desktop closed the connection before it sent your day.");
    // The same when the shell said it, and its `live` ended it.
    let (mut m, _) = live();
    m.heard(Heard::Private);
    m.heard(Heard::Closed);
    m.heard(Heard::Live);
    assert_eq!(m.link(), Link::Closed);
}

#[test]
fn a_chosen_knot_that_is_no_longer_in_the_day_sends_the_eye_back_to_now_and_a_mind_gets_no_hour_of_it() {
    let (mut m, _) = model();
    m.heard(Heard::Day(frame(1, 600.0, &[(900.0, Kind::Meeting, false, "Lunch, 15:00 to 15:30.")])));
    m.select(0);
    assert_eq!(m.eye_at(), 900.0);
    m.heard(Heard::Day(frame(2, 601.0, &[(700.0, Kind::Meeting, false, "Dentist, 11:40 to 11:50.")])));
    assert_eq!(m.selected(), None);
    assert_eq!(m.eye_at(), 601.0, "the eye is at now, not at the time of a knot that is gone");
    assert_eq!(m.hour_for_mind(), "10:00", "and a mind is told the hour of now, never the person's 15:00");
    // It follows now again.
    m.heard(Heard::Day(frame(3, 610.0, &[(700.0, Kind::Meeting, false, "Dentist, 11:40 to 11:50.")])));
    assert_eq!(m.eye_at(), 610.0);
    // A knot that is still there keeps the eye where the person put it.
    m.select(0);
    m.heard(Heard::Day(frame(4, 611.0, &[(700.0, Kind::Meeting, false, "Dentist, 11:40 to 11:50.")])));
    assert_eq!(m.eye_at(), 700.0);
}
