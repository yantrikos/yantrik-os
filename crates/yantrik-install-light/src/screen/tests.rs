use super::*;

#[test]
fn what_a_picture_cost_the_ui_thread_is_its_processor_time_since_the_last_picture() {
    let mut m = Meter::new();
    assert_eq!(m.taken(100.0), None, "the first picture has no last one to count from");
    let cost = m.taken(100.054).unwrap();
    assert!((cost - 0.054).abs() < 1e-4, "{cost}");
    let cost = m.taken(100.060).unwrap();
    assert!((cost - 0.006).abs() < 1e-4, "{cost}");
    // A picture that took the thread no time at all costs nothing.
    assert_eq!(m.taken(100.060), Some(0.0));
}

#[test]
fn a_clock_that_makes_no_sense_is_no_cost_and_the_next_picture_counts_from_the_new_reading() {
    let mut m = Meter::new();
    m.taken(10.0);
    assert_eq!(m.taken(f64::NAN), None);
    assert_eq!(m.taken(5.0).map(|c| c == 0.0), Some(true), "a clock that went back costs nothing, never a negative rest");
    let cost = m.taken(5.02).unwrap();
    assert!((cost - 0.02).abs() < 1e-4, "{cost}");
    assert_eq!(m.taken(f64::INFINITY), None);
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
