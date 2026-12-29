use super::*;

fn dark() -> Option<Found> {
    Some(Found::One(numbered(2).unwrap()))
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
    let note = directory(spoken).expect("the note");
    assert!(note.contains("shell.show_where"), "{note}");
    assert!(note.contains("words"), "one example: {note}");
    assert_eq!(note.matches("shell.show_where").count(), 1, "named once");
    // A sentence about nothing in Settings gets no note, spoken or typed.
    assert_eq!(directory("How do I cook rice?"), None);
    // And a question the desktop answers by itself is not a note.
    assert_eq!(directory("Where do I change my wallpaper?"), None);
}
