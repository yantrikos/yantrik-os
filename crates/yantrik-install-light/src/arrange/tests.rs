use super::*;

#[test]
fn where_there_is_room_nothing_moves_and_the_title_is_where_it_always_was() {
    // 1280 by 800, the Installed screen with no note: the words begin well under the title.
    let a = arrange(800.0, 44.0, 720.0);
    assert_eq!(a, Arrangement { title_y: 800.0 * 0.80, shift: 0.0 });
    // The install screen has no words at all.
    assert_eq!(arrange(800.0, 44.0, 800.0), Arrangement { title_y: 640.0, shift: 0.0 });
}

#[test]
fn when_the_words_come_up_to_the_title_the_light_moves_up_and_they_never_touch() {
    for (h, title, words_top) in [(800.0f32, 44.0f32, 640.0f32), (768.0, 44.0, 600.0), (768.0, 58.0, 580.0), (800.0, 70.0, 620.0), (600.0, 44.0, 470.0)] {
        let a = arrange(h, title, words_top);
        assert!(a.title_y + title + GAP <= words_top + 1e-3, "{h} {title} {words_top}: {a:?}");
        assert!(a.shift > 0.0 && a.shift <= h * MOST_UP + 1e-3);
        assert!((a.shift - (h * TITLE_AT - a.title_y)).abs() < 1e-3, "the light goes up as far as the title");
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
        assert_eq!(arrange(800.0, bad, 500.0), Arrangement { title_y: 640.0, shift: 0.0 });
        assert_eq!(arrange(800.0, 44.0, bad), Arrangement { title_y: 640.0, shift: 0.0 });
    }
    assert_eq!(arrange(0.0, 44.0, 500.0).shift, 0.0);
}

// Round 5 (#1989): the words begin where the reflection is over.

/// A pixel is lit when it is clearly brighter than the glow's faint tail (about 0.015 in luminance) that is all there is far below
/// the name.
const LIT: f32 = 0.025;

/// The last row of the picture that has a lit pixel in it.
fn last_lit_row(rgba: &[u8], w: usize, h: usize) -> usize {
    (0..h).rev().find(|&y| (0..w).any(|x| {
        let i = (y * w + x) * 4;
        crate::ink::luminance([rgba[i], rgba[i + 1], rgba[i + 2]]) > LIT
    })).unwrap_or(0)
}

/// The picture of a name, whole, at 1280 by 800: the last lit row and the first lit row, as a part of the height.
fn lit_rows(typed: &str) -> (f32, f32) {
    let (w, h) = (1280, 800);
    let mut light = crate::Light::new(typed, w, h, false);
    light.frame(30.0, 100, false);
    light.frame(10.0, 100, false);
    assert!(light.whole(), "{typed}");
    let rgba = light.frame(0.0, 100, false);
    let first = (0..h).find(|&y| (0..w).any(|x| crate::ink::luminance([rgba[(y * w + x) * 4], rgba[(y * w + x) * 4 + 1], rgba[(y * w + x) * 4 + 2]]) > LIT)).unwrap();
    (last_lit_row(rgba, w, h) as f32 / h as f32, first as f32 / h as f32)
}

const NAMES: [&str; 5] = ["Pranab", "Ana", "Björg", "Maya", "Maya Venkataraghavan Subramaniam"];

#[test]
fn everything_that_is_written_begins_at_eight_tenths_of_the_height_or_below() {
    assert_eq!(TITLE_AT, 0.80);
    for h in [600.0f32, 768.0, 800.0, 1080.0] {
        assert!((arrange(h, 44.0, h).title_y - h * 0.80).abs() < 1e-3, "{h}: the wait screen");
        // The Installed screen with room under the lines: the same place.
        assert!((arrange(h, 44.0, h * 0.80 + 44.0 + GAP + 1.0).title_y - h * 0.80).abs() < 1e-3, "{h}: the Installed screen");
    }
}

#[test]
fn no_lit_pixel_of_the_reflection_is_in_the_rows_of_the_words() {
    for name in NAMES {
        let (last, first) = lit_rows(name);
        eprintln!("{name}: lit from {first:.3} to {last:.3} of the height");
        assert!(last < TITLE_AT, "{name}: the reflection is lit down to {last:.3}, the words begin at {TITLE_AT}");
        // The wait screen, and the Installed screen where the words come up and the light goes up with them: both ways the first
        // row of the words is below the last lit row of the picture, which goes up with them.
        for (h, title_h, words_top) in [(800.0f32, 44.0f32, 800.0f32), (800.0, 44.0, 700.0), (768.0, 44.0, 640.0), (768.0, 58.0, 650.0), (600.0, 44.0, 540.0)] {
            let at = arrange(h, title_h, words_top);
            assert!(last * h - at.shift < at.title_y, "{name} {h} {words_top}: lit to {} the words from {} ({at:?})", last * h - at.shift, at.title_y);
        }
    }
}

#[test]
fn in_a_small_window_the_lines_still_never_touch_the_words_though_the_name_cannot_go_higher() {
    // 800 by 600 with the note: the words begin at 387, and the picture can go up by 0.2 of the height only.
    let a = arrange(600.0, 37.0, 387.0);
    assert!(a.title_y + 37.0 + GAP <= 387.0 + 1e-3, "{a:?}");
    assert!((a.shift - 600.0 * MOST_UP).abs() < 1e-3, "{a:?}");
}
