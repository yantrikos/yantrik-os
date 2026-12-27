use super::*;

fn near(cost: Option<f32>, want: f32) {
    assert!(cost.is_some_and(|c| (c - want).abs() < 1e-4), "{cost:?}, not {want}");
}

#[test]
fn a_picture_costs_the_least_the_ui_thread_ever_used_between_two() {
    let mut m = Meter::new();
    assert_eq!(m.taken(100.0, true), None, "the first has no last one to count from");
    near(m.taken(100.054, true), 0.054);
    near(m.taken(100.061, true), 0.007);
    near(m.taken(103.0, true), 0.007);
}

#[test]
fn what_was_no_painted_picture_does_not_count() {
    let mut m = Meter::new();
    m.taken(1.0, true);
    assert_eq!(m.taken(1.0002, true), None, "both were taken before the window painted");
    near(m.taken(1.0202, false), 0.02);
    near(m.taken(1.0232, true), 0.02);
}

#[test]
fn a_clock_that_makes_no_sense_changes_nothing() {
    let mut m = Meter::new();
    m.taken(10.0, true);
    assert_eq!(m.taken(f64::NAN, true), None);
    assert_eq!(m.taken(5.0, true), None, "a clock that went back");
    near(m.taken(5.02, true), 0.02);
    near(m.taken(f64::INFINITY, true), 0.02);
}

/// The copying of the system kept the UI thread at half a core with other things, and the light stood still.
#[test]
fn other_work_of_the_ui_thread_does_not_stop_the_light() {
    for (own, paint, other, at_least) in [(0.016, 0.007, 0.6, 3.0), (0.016, 0.007, 0.0, 10.0), (0.02, 0.054, 0.4, 2.0)] {
        let (mut m, mut brake) = (Meter::new(), crate::brake::Brake::new());
        let (mut wall, mut cpu, mut pictures) = (0.0_f64, 0.0_f64, 0);
        while wall < 60.0 {
            let cost = m.taken(cpu, true).unwrap_or(0.0);
            let rest = crate::brake::beat(own, 1.0 / 12.0, brake.after_with(0.0, own, cost).rest);
            let step = f64::from(own + rest);
            wall += step;
            cpu += f64::from(paint) + other * step;
            pictures += 1;
        }
        let rate = pictures as f32 / 60.0;
        assert!(rate >= at_least, "{rate} pictures a second with {other} of a core of other work");
        assert!(rate * (own + paint) < 0.3, "{rate} pictures a second is more than the light may take");
    }
}

#[test]
fn a_picture_is_waited_for_until_it_is_taken_however_long_that_is() {
    let h = Handover::new();
    assert!(!h.waiting(), "nothing was sent");
    h.sent();
    // There is no time in it: any number of looks later it is still waited for.
    for _ in 0..1000 {
        assert!(h.waiting());
    }
    h.taken();
    assert!(!h.waiting());
    // Taking it twice, or a picture nobody sent, is not a new wait.
    h.taken();
    assert!(!h.waiting());
}
