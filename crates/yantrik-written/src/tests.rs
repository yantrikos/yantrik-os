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

// Round 2 (#1989): the letters are thin, a stroke of about 7 % of the height of a capital.

#[test]
fn thinning_takes_the_same_from_each_side_of_a_bar_and_keeps_the_ends_round() {
    // A bar 40 wide and 100 high, in a cover 60 by 120.
    let (w, h) = (60usize, 120usize);
    let mut d = vec![0u8; w * h];
    for y in 10..110 {
        for x in 10..50 {
            d[y * w + x] = 255;
        }
    }
    let t = thin(&d, w, h, 12.0);
    assert_eq!(t.len(), d.len());
    let row = |y: usize| t[y * w..(y + 1) * w].iter().map(|&b| b as f32 / 255.0).sum::<f32>();
    assert!((row(60) - 16.0).abs() < 1.0, "40 less 2 x 12 is 16: {}", row(60));
    assert!(t[60 * w + 30] > 250 && t[60 * w + 18] == 0 && t[60 * w + 42] == 0);
    // Nothing thinned is not touched, and nothing is ever added.
    assert_eq!(thin(&d, w, h, 0.0), d);
    assert!(t.iter().zip(&d).all(|(a, b)| a <= b));
    // A stroke thinner than the thinning goes, and the picture is not the whole of it gone by a hair: a radius past the
    // middle of a 40 bar leaves nothing.
    assert!(thin(&d, w, h, 21.0).iter().all(|&b| b < 128));
}

/// The width of the ink along the middle row of the first stem of `name`, in picture pixels.
fn stem(name: &str) -> f32 {
    let c = Shaper::new().cover(name, 1280, 800).unwrap();
    let y = c.h / 2;
    let row: Vec<f32> = c.data[y * c.w..(y + 1) * c.w].iter().map(|&b| b as f32 / 255.0).collect();
    let first = row.iter().position(|&v| v > 0.5).unwrap();
    let mut sum = 0.0;
    for &v in &row[first.saturating_sub(1)..] {
        if v < 0.02 && sum > 1.0 {
            break;
        }
        sum += v;
    }
    sum / FINE
}

#[test]
fn the_stem_of_a_letter_is_about_seven_percent_of_a_capital() {
    // "I" is a bar in Inter. Maya is at 300 pixels: a capital is 0.73 of that.
    let capital = 0.73 * 300.0;
    let s = stem("I");
    assert!((s - STROKE * capital).abs() < 0.015 * capital, "a stem is {s} pixels, wanted {}", STROKE * capital);
}

#[test]
fn the_thinning_follows_the_size_of_the_letters() {
    // A long name is smaller, and so is its stroke.
    let big = stem("I");
    let small = {
        let c = Shaper::new().cover("Maya Venkataraghavan", 1280, 800).unwrap();
        assert!(c.h < 200);
        stem_of(&c)
    };
    assert!(small < big * 0.8, "{small} against {big}");
}

fn stem_of(c: &Cover) -> f32 {
    // The thinnest cover-wide run of ink on the middle row that is not an edge of a curve: the median of the runs.
    let y = c.h / 2;
    let row = &c.data[y * c.w..(y + 1) * c.w];
    let mut runs = vec![];
    let mut n = 0.0;
    for &b in row {
        if b > 127 {
            n += 1.0;
        } else if n > 0.0 {
            runs.push(n / FINE);
            n = 0.0;
        }
    }
    runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    runs[runs.len() / 2]
}


// Round 4 (#1989): a name that would be cut, a word too tall, and a name written from right to left.

#[test]
fn a_name_that_would_be_cut_is_its_first_word_and_a_first_word_too_long_is_nothing() {
    let long = format!("Maya {}", "a".repeat(60));
    assert_eq!(words(&long), vec!["Maya"], "not cut at forty: the first word");
    assert_eq!(words(&format!("{} Rao", "a".repeat(41))), Vec::<String>::new(), "the first word is itself too long");
    assert_eq!(words(&"a".repeat(40)), vec!["a".repeat(40)], "forty is not cut");
    // Letters are counted, not bytes.
    assert_eq!(words(&"ë".repeat(40)).len(), 1);
}

#[test]
fn a_word_with_a_pile_of_accents_on_one_letter_is_too_tall_to_be_drawn_and_gives_way() {
    let pile = format!("e{}", "\u{301}".repeat(199));
    assert_eq!(words(&format!("Maya {pile}")), vec!["Maya"]);
    assert_eq!(words(&pile), Vec::<String>::new());
    // Three accents are a language, and a word of them is whole.
    assert_eq!(words("Zoe\u{308}\u{301}\u{302}").len(), 1);
    assert_eq!(choose(&pile, 1280.0, 800.0, &mut |_, _| panic!("nothing is measured for it")), None);
}

#[test]
fn height_is_limited_like_width_and_the_search_is_short() {
    // Ink as tall as three times the size: the width fits at once, the height does not.
    let mut calls = 0;
    let (word, size) = choose("Maya", 1280.0, 800.0, &mut |_, s| {
        calls += 1;
        Some((s * 2.0, s * 3.0))
    })
    .unwrap();
    assert_eq!(word, "Maya");
    assert!(size * 3.0 <= 800.0 * TALLEST + 1.0, "{size}");
    assert!(calls <= 90, "{calls} measures");
    // A normal name is not touched by it: 0.7 of the size is far under the limit.
    assert_eq!(choose("Maya", 1280.0, 800.0, &mut ruler).unwrap().1, 300.0);
}

#[test]
fn where_a_name_begins_is_found_from_its_first_letter() {
    assert!(!rtl("Maya"));
    assert!(rtl("מריה"), "Hebrew");
    assert!(rtl("مريم"), "Arabic");
    assert!(rtl("\u{200f}1 מריה"), "digits and marks are not letters");
    assert!(!rtl("Maya מריה") && rtl("מריה Maya"), "the first letter that has a direction says it");
    assert!(!rtl("") && !rtl("123"));
}

#[test]
fn a_hebrew_or_arabic_cover_says_it_is_right_to_left_where_a_font_for_it_exists() {
    for name in ["מריה", "مريم"] {
        let Some(c) = cover(name) else {
            eprintln!("SKIPPED: no font with {name} on this machine");
            continue;
        };
        assert!(c.rtl);
    }
    assert!(!cover("Maya").unwrap().rtl);
}
