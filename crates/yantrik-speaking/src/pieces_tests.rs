use super::pieces::*;

/// A stand-in: every character is a sign, and a piece fits when it has at most `limit` of them.
fn fits(limit: usize) -> impl FnMut(&str) -> Result<Measure<usize>, ()> {
    move |t: &str| Ok(if t.chars().count() <= limit { Measure::Fits(t.len()) } else { Measure::TooLong })
}

fn words(pieces: &[(String, usize)]) -> Vec<String> {
    pieces.iter().flat_map(|(t, _)| t.split_whitespace().map(str::to_string)).collect()
}

#[test]
fn a_sentence_that_fits_is_one_piece_and_is_not_touched() {
    let got = split("Hello there, friend.", &mut fits(100)).unwrap();
    assert_eq!(got, vec![("Hello there, friend.".to_string(), 20)]);
}

#[test]
fn a_long_sentence_is_cut_at_a_comma_and_nothing_is_lost() {
    let text = "The first part is here, and the second part follows it, then the third part ends the whole thing";
    let got = split(text, &mut fits(40)).unwrap();
    assert!(got.len() >= 3, "{got:?}");
    for (t, _) in &got {
        assert!(t.chars().count() <= 40, "{t:?}");
        assert!(t.trim() == t && !t.is_empty());
    }
    assert_eq!(words(&got), text.split_whitespace().collect::<Vec<_>>());
    // a cut at a comma keeps the comma with the piece before it
    assert!(got[0].0.ends_with(','), "{got:?}");
}

#[test]
fn without_a_comma_it_is_cut_at_a_space_never_inside_a_word() {
    let text = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike";
    let got = split(text, &mut fits(25)).unwrap();
    assert!(got.len() >= 3);
    assert_eq!(words(&got), text.split_whitespace().collect::<Vec<_>>());
}

#[test]
fn a_word_that_is_too_long_alone_is_refused_not_cut_or_dropped() {
    let text = format!("short {} end", "x".repeat(60));
    assert_eq!(split(&text, &mut fits(30)).err(), Some(Cut::Unbreakable));
    assert_eq!(split(&"y".repeat(61), &mut fits(30)).err(), Some(Cut::Unbreakable));
}

#[test]
fn a_failure_of_the_measure_is_passed_on() {
    let mut fail = |_: &str| -> Result<Measure<()>, &'static str> { Err("espeak") };
    assert_eq!(split("a b", &mut fail).err(), Some(Cut::Failed("espeak")));
}

#[test]
fn every_piece_is_measured_once_it_is_kept_and_the_measure_decides_the_cut() {
    // the measure counts signs, not characters: here a comma costs nothing and a word costs ten
    let mut m = |t: &str| -> Result<Measure<usize>, ()> {
        let n = t.split_whitespace().count() * 10;
        Ok(if n <= 30 { Measure::Fits(n) } else { Measure::TooLong })
    };
    let got = split("one two three, four five six seven eight", &mut m).unwrap();
    assert!(got.iter().all(|(_, n)| *n <= 30));
    assert_eq!(words(&got).len(), 8);
}
