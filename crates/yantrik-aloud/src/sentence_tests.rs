use crate::sentence::Sentencer;

/// All sentences of `pieces` fed one after the other, and the held rest at the end.
fn cut(pieces: &[&str]) -> Vec<String> {
    let mut s = Sentencer::default();
    let mut out: Vec<String> = pieces.iter().flat_map(|p| s.push(p)).collect();
    out.extend(s.flush());
    out
}

#[test]
fn the_table_of_cases() {
    let cases: &[(&str, &[&str])] = &[
        ("It is done. Anything else?", &["It is done.", "Anything else?"]),
        ("Dr. Rao called. She will ring back.", &["Dr. Rao called.", "She will ring back."]),
        ("The total is 3.5 hours. Fine.", &["The total is 3.5 hours.", "Fine."]),
        ("Meet at 10 a.m. tomorrow.", &["Meet at 10 a.m. tomorrow."]),
        ("Meet at 10 a.m. Then lunch.", &["Meet at 10 a.m.", "Then lunch."]),
        ("Mr. and Mrs. Lee came. Good.", &["Mr. and Mrs. Lee came.", "Good."]),
        ("Ask J. Smith about it. Ok.", &["Ask J. Smith about it.", "Ok."]),
        ("Wow! Really? Yes.", &["Wow!", "Really?", "Yes."]),
        ("She said \"stop.\" Then left.", &["She said \"stop.\"", "Then left."]),
        ("Apples, pears, etc. are fruit.", &["Apples, pears, etc. are fruit."]),
        ("Open notes.txt now. Then save.", &["Open notes.txt now.", "Then save."]),
        ("Wait... then go.", &["Wait... then go."]),
        ("One more", &["One more"]),
    ];
    for (input, want) in cases {
        assert_eq!(cut(&[input]), *want, "{input}");
    }
}

#[test]
fn an_answer_in_pieces_cuts_the_same_as_the_answer_whole() {
    let text = "Dr. Rao said 3.5 hours. It starts at 10 a.m. tomorrow! Is that right? Yes.";
    let whole = cut(&[text]);
    assert_eq!(whole.len(), 4, "{whole:?}");
    // Every way to split it in two, in the middle of a word or of a number included.
    for at in (1..text.len()).filter(|i| text.is_char_boundary(*i)) {
        assert_eq!(cut(&[&text[..at], &text[at..]]), whole, "split at {at}");
    }
    // And one character at a time.
    let chars: Vec<String> = text.chars().map(String::from).collect();
    let refs: Vec<&str> = chars.iter().map(String::as_str).collect();
    assert_eq!(cut(&refs), whole);
}

#[test]
fn a_sentence_is_held_until_the_next_word_begins() {
    let mut s = Sentencer::default();
    assert!(s.push("Done.").is_empty(), "the stop may be part of `Done.txt`");
    assert!(s.push(" ").is_empty(), "or of `a.m.`");
    assert_eq!(s.push("N"), vec!["Done.".to_string()]);
}

#[test]
fn a_line_that_ends_ends_its_sentence() {
    let mut s = Sentencer::default();
    assert!(s.push("Buy milk").is_empty());
    assert_eq!(s.flush().as_deref(), Some("Buy milk"));
    assert_eq!(s.flush(), None);
}

fn words(n: usize, comma_at: Option<usize>) -> String {
    (1..=n).map(|i| if Some(i) == comma_at { format!("w{i},") } else { format!("w{i}") }).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_line_with_no_end_is_cut_at_its_last_comma_or_at_forty_words() {
    let with_comma = words(90, Some(30));
    let parts = cut(&[&with_comma]);
    assert!(parts.len() >= 2, "{parts:?}");
    assert!(parts[0].ends_with("w30,"), "cut at the comma: {:?}", parts[0]);
    for p in &parts {
        assert!(p.split_whitespace().count() <= 40, "{p}");
    }
    assert_eq!(parts.join(" "), with_comma, "nothing is lost");

    let plain = words(100, None);
    let parts = cut(&[&plain]);
    assert_eq!(parts[0].split_whitespace().count(), 40, "{:?}", parts[0]);
    assert_eq!(parts.join(" "), plain);
}

#[test]
fn the_cut_does_not_depend_on_the_size_of_the_pieces() {
    let text = format!("{} Then it ends. {}", words(75, Some(10)), words(45, None));
    let whole = cut(&[&text]);
    let letters: Vec<String> = text.chars().map(String::from).collect();
    let letters: Vec<&str> = letters.iter().map(String::as_str).collect();
    assert_eq!(cut(&letters), whole);
    assert!(whole.len() >= 4, "{whole:?}");
}

#[test]
fn full_width_stops_end_a_sentence() {
    assert_eq!(cut(&["今日は晴れです。明日は雨？はい！終わり"]), ["今日は晴れです。", "明日は雨？", "はい！", "終わり"]);
    assert_eq!(cut(&["\u{300c}行く！\u{300d}と言った。"]), ["\u{300c}行く！\u{300d}", "と言った。"]);
}

#[test]
fn forty_thousand_letters_in_pieces_of_one_do_not_freeze() {
    let start = std::time::Instant::now();
    let mut s = Sentencer::default();
    let mut said = 0;
    for i in 0..40_000 {
        said += s.push(if i % 8 == 7 { " " } else { "a" }).len();
    }
    said += usize::from(s.flush().is_some());
    assert!(said >= 100, "a line with no end is cut: {said}");
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_millis(50), "{took:?}");

    let start = std::time::Instant::now();
    let mut s = Sentencer::default();
    for _ in 0..40_000 {
        s.push("a");
    }
    assert_eq!(s.flush().unwrap().len(), 40_000);
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_millis(50), "one long word: {took:?}");
}
