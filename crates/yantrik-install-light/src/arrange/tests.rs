use super::*;

#[test]
fn where_there_is_room_nothing_moves_and_the_title_is_where_it_always_was() {
    // 1280 by 800, the Installed screen with no note: the words begin well under the title.
    let a = arrange(800.0, 44.0, 640.0);
    assert_eq!(a, Arrangement { title_y: 800.0 * 0.72, shift: 0.0 });
    // The install screen has no words at all.
    assert_eq!(arrange(800.0, 44.0, 800.0), Arrangement { title_y: 576.0, shift: 0.0 });
}

#[test]
fn when_the_words_come_up_to_the_title_the_light_moves_up_and_they_never_touch() {
    for (h, title, words_top) in [(800.0f32, 44.0f32, 540.0f32), (768.0, 44.0, 500.0), (768.0, 58.0, 470.0), (800.0, 70.0, 520.0), (600.0, 44.0, 430.0)] {
        let a = arrange(h, title, words_top);
        assert!(a.title_y + title + GAP <= words_top + 1e-3, "{h} {title} {words_top}: {a:?}");
        assert!(a.shift > 0.0 && a.shift <= h * MOST_UP + 1e-3);
        assert!((a.shift - (h * 0.72 - a.title_y)).abs() < 1e-3, "the light goes up as far as the title");
    }
}

#[test]
fn the_light_goes_up_only_as_far_as_the_name_stays_in_the_picture() {
    let a = arrange(800.0, 44.0, 100.0);
    assert!(a.shift <= 800.0 * MOST_UP + 1e-3, "{a:?}");
    assert!(a.title_y >= 0.0);
}

#[test]
fn what_cannot_be_measured_is_where_it_was() {
    for bad in [f32::NAN, f32::INFINITY, -5.0] {
        assert_eq!(arrange(800.0, bad, 500.0), Arrangement { title_y: 576.0, shift: 0.0 });
        assert_eq!(arrange(800.0, 44.0, bad), Arrangement { title_y: 576.0, shift: 0.0 });
    }
    assert_eq!(arrange(0.0, 44.0, 500.0).shift, 0.0);
}
