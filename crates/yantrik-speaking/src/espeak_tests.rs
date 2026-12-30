use super::espeak::*;
use super::ids::VOCAB;
use super::speak::Phonemizer;

fn c(w: &str, s: Option<char>) -> (String, Option<char>) {
    (w.to_string(), s)
}

#[test]
fn clauses_keep_their_stops_and_a_stop_inside_a_word_is_no_stop() {
    assert_eq!(clauses("Hello there, my friend. Is it 3.5 percent?"), [c("Hello there", Some(',')), c("my friend", Some('.')), c("Is it 3.5 percent", Some('?'))]);
    assert_eq!(clauses("It is the U.S. Army"), [c("It is the U.S", Some('.')), c("Army", None)]);
    assert_eq!(clauses("no stop at all"), [c("no stop at all", None)]);
    assert_eq!(clauses("Wait: what; no!"), [c("Wait", Some(':')), c("what", Some(';')), c("no", Some('!'))]);
    assert!(clauses("  ").is_empty());
}

#[test]
fn phonemes_are_joined_with_the_stops_put_back_without_a_space_before_them() {
    assert_eq!(assemble(vec![c("həlˈoʊ", Some(',')), c("ðɛɹ", Some('.'))]), "həlˈoʊ, ðɛɹ.");
    assert_eq!(assemble(vec![c("a", None), c("", Some('.')), c("b", None)]), "a b");
    assert_eq!(assemble(vec![c("", Some('.'))]), "");
    assert_eq!(assemble(vec![]), "");
}

/// The last letter of a clause was lost: `espeak-ng --stdin` drops the last sign of a text with no line end. With the real program.
#[test]
fn the_last_sound_of_a_clause_is_said() {
    if !std::path::Path::new("/usr/bin/espeak-ng").exists() {
        eprintln!("espeak-ng is not installed here: skipped");
        return;
    }
    for (text, ends) in [("today", "A"), ("kitchen", "n"), ("minutes", "s"), ("dog", "ɡ"), ("calendar", "ɹ"), ("Open the calendar", "ɹ")] {
        let ph = Espeak.phonemes(text).unwrap();
        assert!(ph.ends_with(ends), "{text} -> {ph}");
    }
    let ph = Espeak.phonemes("I went today, then home.").unwrap();
    assert!(ph.contains("A, ") && ph.ends_with("m."), "{ph}");
}

/// With the real program, where it is installed (the image has it): the signs that come out are all in the model's table.
#[test]
fn what_the_real_program_says_is_all_in_the_models_table() {
    if !std::path::Path::new("/usr/bin/espeak-ng").exists() {
        eprintln!("espeak-ng is not installed here: skipped");
        return;
    }
    for text in [
        "Hello there, my friend.",
        "The quick brown fox jumps over the lazy dog!",
        "Church, judge, bird, thought, measure, button, little, better.",
        "It is 3.5 percent, or about 12 thousand dollars?",
        "I'll go home now; she won't, they aren't.",
        "Opening the notes app: one moment please.",
    ] {
        let ph = Espeak.phonemes(text).unwrap();
        assert!(!ph.is_empty(), "{text}");
        let unknown: Vec<char> = ph.chars().filter(|c| !VOCAB.iter().any(|(s, _)| s == c)).collect();
        assert!(unknown.is_empty(), "{text} -> {ph}: {unknown:?}");
        assert!(ph.contains(' '), "{ph}");
    }
    assert_eq!(Espeak.phonemes("...").unwrap(), "", "a text with no word in it has nothing to say");
}
