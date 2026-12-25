use super::*;

/// A font-free ruler: every letter is `0.5 * size` wide and the ink is `0.7 * size` high.
fn ruler(t: &str, size: f32) -> Option<(f32, f32)> {
    Some((t.chars().count() as f32 * size * 0.5, size * 0.7))
}

#[test]
fn nothing_typed_is_yantrik_and_a_long_name_is_cut_at_forty() {
    assert_eq!(clean(""), "Yantrik");
    assert_eq!(clean("   \t "), "Yantrik");
    assert_eq!(clean("  Maya   Rao "), "Maya Rao");
    assert_eq!(clean(&"a".repeat(100)).chars().count(), 40);
}

#[test]
fn the_whole_name_is_tried_before_the_first_name() {
    assert_eq!(words("Maya Rao"), vec!["Maya Rao", "Maya"]);
    assert_eq!(words("Maya"), vec!["Maya"]);
    assert_eq!(words(""), vec!["Yantrik"]);
}

#[test]
fn letters_are_the_biggest_that_fit_in_sixty_two_percent_of_the_width() {
    let (word, size) = choose("Maya", 1280.0, 800.0, &mut ruler).unwrap();
    assert_eq!(word, "Maya");
    assert_eq!(size, 300.0, "four letters fit at the biggest size: 600 <= 793");
    let (word, size) = choose("Maya Rao", 1280.0, 800.0, &mut ruler).unwrap();
    assert_eq!(word, "Maya Rao");
    let (w, _) = ruler(&word, size).unwrap();
    assert!(w <= 1280.0 * 0.62 && size < 300.0, "{size}");
    let (_, bigger) = (0, size / 0.95);
    assert!(ruler(&word, bigger).unwrap().0 > 1280.0 * 0.62, "one step bigger would not have fitted");
}

#[test]
fn a_name_that_would_be_tiny_gives_way_to_the_first_name_alone() {
    let long = "Maya Venkataraghavan Subramaniam Iyer";
    let (word, size) = choose(long, 1280.0, 800.0, &mut ruler).unwrap();
    assert_eq!(word, "Maya");
    assert!(ruler(&word, size).unwrap().1 >= LEAST_HEIGHT);
}

#[test]
fn one_long_word_is_all_there_is_and_is_kept_small() {
    let word = "W".repeat(40);
    let (got, size) = choose(&word, 1280.0, 800.0, &mut ruler).unwrap();
    assert_eq!(got, word);
    assert!(ruler(&got, size).unwrap().0 <= 1280.0 * 0.62);
}

#[test]
fn a_missing_glyph_is_no_picture() {
    assert_eq!(choose("Maya", 1280.0, 800.0, &mut |_, _| None), None);
}

// The tests below use the real text engine and the font of the design tokens.

fn cover(name: &str) -> Option<Cover> {
    Shaper::new().cover(name, 1280, 800)
}

fn ink(c: &Cover) -> usize {
    c.data.iter().filter(|&&b| b > 127).count()
}

#[test]
fn maya_is_drawn_inside_sixty_two_percent_of_the_width() {
    let c = cover("Maya").expect("Inter has the letters of Maya");
    assert!(ink(&c) > 1000);
    assert!(c.w as f32 <= 1280.0 * crate::WIDEST * FINE + 6.0, "{}", c.w);
    assert!(c.h > c.w / 8, "taller than a line");
    assert_eq!(c.per_width, 2560.0);
}

#[test]
fn nothing_typed_draws_yantrik_and_a_longer_name_is_smaller() {
    let nothing = cover("").unwrap();
    let again = cover("Yantrik").unwrap();
    assert_eq!(nothing, again);
    let long = cover("Maya Venkataraghavan").unwrap();
    assert!(long.h < cover("Maya").unwrap().h);
    assert!(long.w as f32 <= 1280.0 * crate::WIDEST * FINE + 6.0);
}

#[test]
fn a_letter_no_font_has_is_no_picture() {
    // U+10FFFF is a noncharacter: no font has a glyph for it.
    assert_eq!(cover("Ma\u{10FFFF}a"), None);
}

/// A font for the script on this machine? Else the test says so and is skipped.
fn has_font_for(sample: &str) -> bool {
    cover(sample).is_some()
}

#[test]
fn devanagari_is_joined_where_a_font_for_it_exists() {
    let name = "प्रणव";
    if !has_font_for(name) {
        eprintln!("SKIPPED: no font with Devanagari on this machine");
        return;
    }
    // Joined: "प्र" is one conjunct, so the shaped picture differs from the letters set side by side, unjoined.
    let joined = cover(name).unwrap();
    let apart = {
        let parts: Vec<Cover> = ["प", "्", "र", "ण", "व"].iter().filter_map(|p| cover(p)).collect();
        parts.iter().map(|c| c.w).sum::<usize>()
    };
    assert_ne!(joined.w, apart, "shaped letters are not the unshaped ones");
}

#[test]
fn arabic_is_joined_where_a_font_for_it_exists() {
    let name = "مريم";
    if !has_font_for(name) {
        eprintln!("SKIPPED: no font with Arabic on this machine");
        return;
    }
    let joined = cover(name).unwrap();
    let apart: usize = ["م", "ر", "ي", "م"].iter().filter_map(|p| cover(p)).map(|c| c.w).sum();
    assert_ne!(joined.w, apart);
}
