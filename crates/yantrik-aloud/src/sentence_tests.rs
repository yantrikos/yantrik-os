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
    assert!(took < std::time::Duration::from_millis(500), "{took:?}");

    let start = std::time::Instant::now();
    let mut s = Sentencer::default();
    let mut total = 0;
    for _ in 0..40_000 {
        total += s.push("a").iter().map(String::len).sum::<usize>();
    }
    total += s.flush().unwrap().len();
    assert_eq!(total, 40_000, "cut into pieces, nothing lost");
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_millis(500), "one long word: {took:?}");
}

fn run_of(sign: &str, whole: bool) -> std::time::Duration {
    let start = std::time::Instant::now();
    let mut s = Sentencer::default();
    if whole {
        s.push(&sign.repeat(40_000));
    } else {
        for _ in 0..40_000 {
            s.push(sign);
        }
    }
    s.flush();
    start.elapsed()
}

#[test]
fn no_run_of_one_sign_is_searched_twice() {
    for sign in [" ", "\t", ".", "\"", "]", "[", ",", "\u{3002}", "a", "!", ")", "\u{3011}"] {
        for whole in [false, true] {
            let took = run_of(sign, whole);
            assert!(took < std::time::Duration::from_secs(1), "{sign:?} whole={whole}: {took:?}");
        }
    }
}

#[test]
fn a_dot_and_then_spaces_without_end_do_not_freeze() {
    let start = std::time::Instant::now();
    let mut s = Sentencer::default();
    s.push("Wait.");
    for _ in 0..40_000 {
        s.push(" ");
    }
    s.flush();
    assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
}

#[test]
fn a_piece_is_cut_at_three_hundred_characters_at_a_space_if_there_is_one() {
    let long: String = "a".repeat(1000);
    let pieces = cut(&[&long]);
    assert!(pieces.len() >= 4 && pieces.iter().all(|p| p.chars().count() <= 300), "{:?}", pieces.iter().map(|p| p.len()).collect::<Vec<_>>());
    assert_eq!(pieces.concat(), long, "nothing is lost");
    let spaced = "ab ".repeat(200);
    let pieces = cut(&[&spaced]);
    assert!(pieces.iter().all(|p| p.chars().count() <= 300 && p.ends_with("ab") && p.starts_with("ab")), "{pieces:?}");
    // The same, letter by letter, and with characters of three bytes.
    let letters: Vec<String> = long.chars().map(String::from).collect();
    assert_eq!(cut(&letters.iter().map(String::as_str).collect::<Vec<_>>()), cut(&[&long]));
    let wide = "\u{3042}".repeat(700);
    assert!(cut(&[&wide]).iter().all(|p| p.chars().count() <= 300));
}

#[test]
fn a_run_of_digits_is_never_cut_in_two() {
    // A stop between two groups of digits is no end of a sentence.
    assert_eq!(cut(&["The card is 4111 1111. 1111 1111. Fine."]), ["The card is 4111 1111. 1111 1111.", "Fine."]);
    // The cut at 300 characters falls before the run, not inside it.
    let text = format!("{}4111 1111 1111 1111 end", "word ".repeat(59));
    assert!(cut(&[&text]).iter().any(|s| s.contains("4111 1111 1111 1111")), "{:?}", cut(&[&text]));
    // The cut at forty words too.
    let text = format!("{}4111 1111 1111 1111 end", "w ".repeat(38));
    assert!(cut(&[&text]).iter().any(|s| s.contains("4111 1111 1111 1111")), "{:?}", cut(&[&text]));
}
