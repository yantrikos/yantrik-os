use super::*;

const MEMINFO: &str = "MemTotal:        8123456 kB\nMemFree:          100000 kB\nMemAvailable:     512000 kB\nBuffers:            1000 kB\n";

#[test]
fn memory_available_is_read_from_proc_meminfo() {
    assert_eq!(mem_available_kb(MEMINFO), Some(512_000));
    assert_eq!(mem_available_kb("MemTotal: 1 kB\n"), None);
    assert_eq!(mem_available_kb("MemAvailable: lots kB\n"), None);
    assert_eq!(mem_available_kb(""), None);
}

#[test]
fn under_six_hundred_megabytes_free_the_plain_progress_is_shown() {
    let with = |kb: u64| format!("MemAvailable: {kb} kB\n");
    assert!(!enough_memory(Some(&with(600 * 1024 - 1))));
    assert!(enough_memory(Some(&with(600 * 1024))));
    assert!(enough_memory(Some(&with(8_000_000))));
    assert!(!enough_memory(Some(MEMINFO)), "500 MB is under");
    // What cannot be read is not a licence to take a picture's worth of memory from an install.
    assert!(!enough_memory(Some("nothing useful")));
    assert!(!enough_memory(None));
}

#[test]
fn the_light_is_not_on_before_its_first_picture_and_not_for_long_without_a_new_one() {
    let mut lamp = Lamp::new();
    assert!(!lamp.is_on(), "a light that has not drawn yet is not on");
    assert!(!lamp.tick(10.0), "and there is nothing to put out");
    assert!(!lamp.is_dead(), "a slow start is not a dead light");
    assert!(lamp.picture(11.0), "the first picture puts it on");
    assert!(lamp.tick(13.9), "under 3 s since the picture");
    assert!(lamp.picture(14.0));
    assert!(lamp.tick(16.9));
    assert!(!lamp.tick(17.1), "3 s with no new picture: the plain progress is back");
    assert!(lamp.is_dead());
}

#[test]
fn a_light_that_went_out_stays_out_for_this_install() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    lamp.tick(5.0);
    assert!(!lamp.picture(5.1), "a late picture does not bring it back");
    assert!(!lamp.is_on());
    assert!(!lamp.tick(5.2));
    // The next install has its own.
    let mut next = Lamp::new();
    assert!(next.picture(0.0));
}

#[test]
fn a_light_that_is_put_out_by_its_thread_ending_stays_out() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    lamp.put_out();
    assert!(!lamp.is_on() && lamp.is_dead());
    assert!(!lamp.picture(0.1));
}

#[test]
fn only_the_newest_light_is_current() {
    let epoch = Epoch::new();
    let first = epoch.begin();
    assert!(epoch.is_current(first));
    let second = epoch.begin();
    assert_ne!(first, second);
    assert!(!epoch.is_current(first), "an old light can change nothing");
    assert!(epoch.is_current(second));
    assert!(!epoch.is_current(0), "and a light that never began is not one");
}

#[test]
fn a_light_whose_thread_ended_with_the_name_whole_stays_on_and_is_not_watched_any_more() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    lamp.finish();
    assert!(lamp.is_finished());
    assert!(lamp.tick(100.0), "the last picture stands on the Installed screen; no new one is coming");
    assert!(lamp.is_on() && !lamp.is_dead());
    // A light that never drew is not finished by a thread that ended: it is out.
    let mut none = Lamp::new();
    none.finish();
    assert!(!none.is_on());
}

// Round 5 (#1989): a busy machine.

#[test]
fn the_three_seconds_count_from_the_end_of_the_rest() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    // After a picture the light rests until 6.0 s (a busy machine's three times as long): that is not a dead light.
    lamp.resting(6.0);
    assert!(lamp.tick(8.9), "under 3 s since the rest was over");
    assert!(!lamp.tick(9.1), "3 s after the rest, and no picture");
    assert!(lamp.is_dead());
}

#[test]
fn a_picture_that_waits_to_be_shown_is_a_light_that_is_alive() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    lamp.posted(1.0);
    assert!(lamp.tick(30.0), "the screen is busy, not the light");
    assert!(lamp.picture(30.5));
    assert!(lamp.tick(33.0));
    assert!(!lamp.tick(33.6), "and once it is shown, the count begins again");
}

#[test]
fn a_rest_never_goes_back() {
    let mut lamp = Lamp::new();
    lamp.picture(0.0);
    lamp.resting(10.0);
    lamp.resting(2.0);
    assert!(lamp.tick(12.9));
    assert!(!lamp.tick(13.1));
}

#[test]
fn a_shape_that_hangs_for_more_than_twenty_seconds_ends_the_shells_timer() {
    let mut lamp = Lamp::new();
    assert!(!lamp.tick(19.9) && !lamp.is_dead(), "a slow start is still a start");
    assert!(!lamp.tick(20.1));
    assert!(lamp.is_dead(), "put out, so that the timer's check of is_dead ends it and the thread is told to quit");
    assert!(!lamp.picture(21.0), "and a picture that comes late does not bring it back");
}

#[test]
fn a_light_that_has_drawn_is_not_a_shape_that_hangs() {
    let mut lamp = Lamp::new();
    lamp.picture(19.0);
    assert!(lamp.tick(21.5), "20 s after the start is nothing once the first picture is on");
    assert!(SHAPING_LIMIT >= 20.0);
}
