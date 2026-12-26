use super::*;

/// The light with a made-up clock: a picture costs `cost(n)` seconds of work, and the rest after it is slept in full.
fn play(brake: &mut Brake, pictures: usize, cost: impl Fn(usize) -> f32) -> (f32, f32, usize) {
    let (mut now, mut busy) = (0.0f32, 0.0f32);
    for n in 0..pictures {
        let started = now;
        now += cost(n);
        busy += cost(n);
        let verdict = brake.after(started, now);
        if verdict.give_up {
            return (busy, now, n + 1);
        }
        now += verdict.rest;
    }
    (busy, now, pictures)
}

#[test]
fn the_light_rests_three_times_as_long_as_the_picture_took() {
    let mut b = Brake::new();
    assert!((b.after(10.0, 10.04).rest - 0.12).abs() < 1e-5);
    assert!((b.after(10.2, 10.3).rest - 0.30).abs() < 1e-5);
    assert_eq!(b.after(1.0, 1.0).rest, 0.0, "a picture that took nothing rests for nothing");
    // A clock that goes backwards (it was set) is not a reason for a negative or a long sleep.
    assert_eq!(b.after(5.0, 4.0).rest, 0.0);
    assert_eq!(b.after(f32::NAN, 4.0).rest, 0.0);
}

#[test]
fn the_light_never_takes_more_than_a_quarter_of_a_core() {
    for took in [0.01f32, 0.04, 0.1, 0.2, 0.249] {
        let (busy, total, _) = play(&mut Brake::new(), 200, |_| took);
        assert!(busy / total <= 0.25 + 1e-4, "{took}: {}", busy / total);
    }
}

#[test]
fn ten_slow_pictures_in_a_row_end_the_light_and_a_quick_one_between_starts_again() {
    let mut b = Brake::new();
    for n in 0..9 {
        assert!(!b.after(n as f32, n as f32 + 0.26).give_up, "{n}");
    }
    assert!(!b.after(9.0, 9.05).give_up, "a quick one breaks the run");
    for n in 0..9 {
        assert!(!b.after(20.0 + n as f32, 20.26 + n as f32).give_up);
    }
    assert!(b.after(40.0, 40.26).give_up, "the tenth in a row");
    assert!(b.after(50.0, 50.01).give_up, "for good");
    let (_, _, drawn) = play(&mut Brake::new(), 1000, |_| 0.3);
    assert_eq!(drawn, 10);
    let (_, _, drawn) = play(&mut Brake::new(), 100, |_| 0.25);
    assert_eq!(drawn, 100, "250 ms is not over 250 ms");
}

#[test]
fn it_waits_at_least_the_frame_and_at_least_the_rest() {
    assert!((pause(0.01, 1.0 / 12.0) - (1.0 / 12.0 - 0.01)).abs() < 1e-5, "a quick picture: the usual twelve a second");
    assert!((pause(0.1, 1.0 / 12.0) - 0.3).abs() < 1e-5, "a slow one: three times as long");
}

// Round 5 (#1989): a busy machine.

#[test]
fn the_light_draws_at_nice_five_and_shapes_the_name_at_the_normal_priority() {
    assert_eq!(NICE, 5, "nice 19 on a busy machine takes 1.8 s for one picture and the lamp goes out");
    assert_eq!(SHAPING_NICE, 0, "0.1 s of shaping was 8 s on busy cores at nice 19");
}

#[test]
fn the_rest_is_three_times_the_light_and_the_screen_together() {
    let mut b = Brake::new();
    // 14 ms of the light's processor time and 54 ms to put the picture on the screen: 3 times 68 ms.
    assert!((b.after_with(10.0, 10.014, 0.054).rest - 0.204).abs() < 1e-5);
    assert!((b.after(10.0, 10.014).rest - 0.042).abs() < 1e-5, "the light alone is what it was");
    assert_eq!(b.after_with(1.0, 1.0, f32::NAN).rest, 0.0);
    assert_eq!(b.after_with(1.0, 1.0, -3.0).rest, 0.0);
    // The paint is not what makes a picture slow: the light's own time is.
    for n in 0..30 {
        assert!(!b.after_with(n as f32, n as f32 + 0.01, 1.0).give_up);
    }
}

#[test]
fn a_picture_waits_the_beat_or_the_rest_whichever_is_longer() {
    let every = 1.0 / 12.0;
    assert!((beat(0.01, every, 0.204) - 0.204).abs() < 1e-5, "the rest of both");
    assert!((beat(0.01, every, 0.0) - (every - 0.01)).abs() < 1e-5, "or the usual twelve a second");
    assert_eq!(beat(5.0, every, 0.0), 0.0);
}

#[test]
fn what_a_picture_cost_is_the_threads_own_time_and_its_helpers() {
    assert!((worked(0.014, 0.012) - 0.026).abs() < 1e-6);
    assert_eq!(worked(0.014, 0.0), 0.014);
    // What makes no sense is no time, and never takes the rest of the good half with it.
    assert_eq!(worked(0.014, f32::NAN), 0.014);
    assert_eq!(worked(f32::NAN, 0.01), 0.01);
    assert_eq!(worked(-1.0, -1.0), 0.0);
}

#[test]
fn the_helpers_half_makes_the_rest_longer() {
    let mut b = Brake::new();
    let alone = b.after(0.0, worked(0.014, 0.0)).rest;
    let both = b.after(0.0, worked(0.014, 0.012)).rest;
    assert!((both - alone - 0.036).abs() < 1e-5, "{alone} {both}");
}
