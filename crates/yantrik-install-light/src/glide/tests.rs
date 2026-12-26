use super::*;

#[test]
fn the_name_takes_six_tenths_of_a_second_and_with_reduce_motion_no_time() {
    assert_eq!(millis(false), 600);
    assert_eq!(millis(true), 0, "a plain change");
}

#[test]
fn a_glide_begins_and_ends_still_and_is_quickest_in_the_middle() {
    assert_eq!(eased(0.0), 0.0);
    assert_eq!(eased(SECONDS), 1.0);
    assert_eq!(eased(-1.0), 0.0);
    assert_eq!(eased(5.0), 1.0);
    assert_eq!(eased(f32::NAN), 1.0, "what cannot be told is where it was going");
    assert!((eased(SECONDS / 2.0) - 0.5).abs() < 1e-3);
    // Slow at the ends: the first tenth of the time is far less than a tenth of the way, and so is the last.
    assert!(eased(SECONDS * 0.1) < 0.05, "{}", eased(SECONDS * 0.1));
    assert!(eased(SECONDS * 0.9) > 0.95);
    // It never goes back.
    let mut last = 0.0;
    for i in 0..=100 {
        let v = eased(SECONDS * i as f32 / 100.0);
        assert!(v >= last, "{i}: {v} < {last}");
        last = v;
    }
}
