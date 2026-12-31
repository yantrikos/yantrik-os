use super::*;

fn dark() -> Option<Found> {
    Some(Found::One(numbered(2).unwrap()))
}

#[test]
fn audio_words_find_the_same_row_in_search_and_show_where() {
    for (word, row) in [
        ("microphone", "Microphone"), ("headset", "Microphone"),
        ("speakers", "Speakers"), ("sound", "Speakers"),
    ] {
        let Found::One(place) = lookup(word) else { panic!("no setting for {word}") };
        assert_eq!((place.page, place.name), (5, row));
        assert_eq!(crate::config_store::setting_index::search(word), [place.page]);
        assert_eq!(question(&format!("Where do I change the {word}?")), Some(Found::One(place)));
    }
}

#[test]
fn a_spoken_question_is_found_behind_a_few_stray_words() {
    // The sentence the owner said on the first laptop, as speech wrote it.
    assert_eq!(question("In the please show me where I can turn the dark mode."), dark());
    for said in [
        "please show me where I can turn the dark mode",
        "um okay show me where I turn the dark mode",
        "hey can you show me where I can switch the dark mode",
        "so where do I put the dark mode",
        "ok so um please show me where to turn the dark mode",
        "show me where I can turn on dark mode",
        "show me where to turn the dark mode?",
    ] {
        assert_eq!(question(said), dark(), "{said}");
    }
}

#[test]
fn the_word_on_is_not_needed() {
    assert_eq!(question("where can I turn the dark mode"), dark());
    assert_eq!(question("where can I switch the dark mode"), dark());
    assert_eq!(question("how do I put the dark mode"), dark());
    assert_eq!(question("where can I turn the light mode"), Some(Found::One(numbered(3).unwrap())));
}

#[test]
fn what_was_typed_still_reads_as_before() {
    assert_eq!(question("Where can I turn on dark mode?"), dark());
    assert_eq!(question("show me where to change the text size").map(|f| matches!(f, Found::One(_))), Some(true));
    assert_eq!(subject("how do I turn off dark mode").as_deref(), Some("light mode"));
}

/// A sentence that is about something else goes to the mind, whatever the words in it.
#[test]
fn a_sentence_about_something_else_stays_with_the_mind() {
    for said in [
        "tell Anna to show me where the party is",
        "tell Anna to show me where I can turn the dark mode",
        "write a note: show me where the dark mode is",
        "write a note show me where I can turn the dark mode",
        "ask Bob where I can turn the dark mode",
        "remind me to show me where the dark mode is",
        "send an email saying show me where I can turn the dark mode",
        "Anna said show me where I can turn the dark mode",
        "my mother asked where do I turn the dark mode in her phone",
        "please show me where the nearest pharmacy is",
        "one two three four five show me where I can turn the dark mode",
        "show me where I can turn the dark mode and email it to Bob",
    ] {
        assert_eq!(question(said), None, "{said}");
    }
}

#[test]
fn at_most_four_stray_words() {
    assert!(question("well um so hey now where do I turn the dark mode").is_none(), "five before it");
    assert_eq!(question("well um so hey where do I turn the dark mode"), dark(), "four");
}

#[test]
fn the_words_of_a_place_that_gives_something_away_are_still_no_question() {
    for said in ["please show me where I can turn the lock", "um show me where I can turn the name", "please show me where to put the usage"] {
        assert_eq!(question(said), None, "{said}");
    }
}

#[test]
fn the_note_goes_to_a_mind_for_spoken_words_too_and_names_the_act() {
    let spoken = "Where can I get help with settings?";
    let note = directory(spoken, true).expect("the note");
    assert!(note.contains("shell.show_where"), "{note}");
    assert!(note.contains("words"), "one example: {note}");
    assert_eq!(note.matches("shell.show_where").count(), 1, "named once");
    // A sentence about nothing in Settings gets no note, spoken or typed.
    assert_eq!(directory("How do I cook rice?", true), None);
    // And a question the desktop answers by itself is not a note.
    assert_eq!(directory("Where do I change my wallpaper?", true), None);
}

/// A program's words (a message from a phone, a hand-off, a recipe step) are no question the person asked, so they get
/// no note from the desktop (#2153, round 2: the `typed` check of main, put back).
#[test]
fn a_programs_words_get_no_note() {
    let said = "Where can I get help with settings?";
    assert!(directory(said, true).is_some());
    assert_eq!(directory(said, false), None);
    let context = with_directory("ctx".into(), said, false);
    assert_eq!(context, "ctx");
    assert_ne!(with_directory("ctx".into(), said, true), "ctx");
}

#[test]
fn a_last_is_are_on_or_off_is_taken_off() {
    for said in [
        "Can you show me where the dark mode is?",
        "show me where the dark mode is",
        "where can I turn the dark mode off?",
        "where can I turn the dark mode on",
        "please show me where the dark mode is",
    ] {
        assert_eq!(question(said), dark(), "{said}");
    }
    assert!(question("show me where my wallpaper is").is_some(), "wallpaper");
}

#[test]
fn a_last_is_on_or_off_does_not_take_a_sentence_from_the_mind() {
    for said in [
        "show me where the party is",
        "tell Anna to show me where the party is",
        "where do I turn the oven off",
        "write a note: show me where the dark mode is",
        "ask Bob where the dark mode is",
        "where is the dark mode",
    ] {
        assert_eq!(question(said), None, "{said}");
    }
}
