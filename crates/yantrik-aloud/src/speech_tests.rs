//! Said as a person says it: times, signs, units. Nothing a person may need is dropped without a word, and English only is rewritten.

use crate::table_tests::always;
use crate::CODE_ON_SCREEN;

fn heard(answer: &str) -> Vec<String> {
    always("hi", answer)
}

#[test]
fn signs_and_units_are_said_and_not_dropped() {
    for (written, said) in [
        ("It is \u{2212}5 \u{b0}C today.", "It is minus five degrees Celsius today."),
        ("It is -5 \u{b0}C today.", "It is minus five degrees Celsius today."),
        ("The room is 20 m\u{b2} wide.", "The room is 20 square metres wide."),
        ("Keep it \u{2265} 20 and \u{2264} 30, \u{2248} 25.", "Keep it at least 20 and at most 30, about 25."),
        ("CO\u{2082} is a gas.", "C O two is a gas."),
        ("The word \u{3bb}\u{3cc}\u{3b3}\u{3bf}\u{3c2} is Greek.", "The word \u{3bb}\u{3cc}\u{3b3}\u{3bf}\u{3c2} is Greek."),
    ] {
        assert_eq!(heard(written), [said], "{written}");
    }
}

#[test]
fn only_a_real_formula_is_left_out_and_the_screen_is_named_once() {
    assert_eq!(heard("The decay goes as 1/\u{3bb}\u{2074} in total. Then it stops."), ["The decay goes as in total.", CODE_ON_SCREEN, "Then it stops."]);
    assert_eq!(heard("It is \u{3bb}\u{2074}/k_B for both. And \u{3bb}\u{b2}/k_B too."), ["It is for both.", CODE_ON_SCREEN, "And too."]);
    // A whole sentence that is left out is named too.
    assert_eq!(heard("1/\u{3bb}\u{2074} \u{3bb}\u{b2}/\u{3c9}\u{2074}."), [CODE_ON_SCREEN]);
}

#[test]
fn a_time_gets_its_part_of_the_day_only_with_a_sign_of_it() {
    for (written, said) in [
        ("Meet at 1:30 tomorrow.", "Meet at one thirty tomorrow."),
        ("Meet at 9:15 PM.", "Meet at nine fifteen in the evening."),
        ("Meet at 21:15 please.", "Meet at nine fifteen in the evening please."),
        ("Meet at 09:00 please.", "Meet at nine o'clock please."),
        ("Meet at 9 am sharp.", "Meet at 9 am sharp."),
        ("Open 10:00-11:30 daily.", "Open ten to eleven thirty daily."),
        ("Read John 3:16 for that.", "Read John 3:16 for that."),
        ("The ratio is 1:10 here.", "The ratio is 1:10 here."),
    ] {
        assert_eq!(heard(written), [said], "{written}");
    }
}

/// Minds write times, dates and numbers in bold, in brackets and in quotes: they are read as if nothing stood around them.
#[test]
fn a_mark_or_a_bracket_around_it_changes_nothing() {
    for (written, said) in [
        ("09:00", "nine o'clock"),
        ("21:15", "nine fifteen in the evening"),
        ("10:00-11:30", "ten to eleven thirty"),
        ("9:15 PM", "nine fifteen in the evening"),
        ("Wed 30 Dec", "Wednesday, the 30th of December"),
        ("3 March", "3 March"),
        ("2026-12-29", "29 December 2026"),
        ("5 \u{b0}C", "5 degrees Celsius"),
        ("16GB", "16 gigabytes"),
        ("~5 minutes", "about 5 minutes"),
    ] {
        for (open, close) in [("", ""), ("**", "**"), ("*", "*"), ("_", "_"), ("__", "__"), ("~~", "~~"), ("(", ")"), ("[", "]"), ("\"", "\""), ("\u{201c}", "\u{201d}"), ("**(", ")**")] {
            assert_eq!(heard(&format!("Meet the others at {open}{written}{close} there.")), [format!("Meet the others at {said} there.")]);
            // The full stop outside the marks, and inside them.
            assert_eq!(heard(&format!("Meet the others at {open}{written}{close}.")), [format!("Meet the others at {said}.")]);
            assert_eq!(heard(&format!("Meet the others at {open}{written}.{close}")), [format!("Meet the others at {said}.")]);
        }
    }
    // The whole sentence in bold, and one as it was heard on a machine.
    assert_eq!(heard("**Call the dentist at 09:00**."), ["Call the dentist at nine o'clock."]);
    assert_eq!(heard("- **09:00** Call the dentist at the corner"), ["nine o'clock Call the dentist at the corner"]);
    assert_eq!(
        heard("Tomorrow (Wed 30 Dec) you have one thing: **Call the dentist at 09:00**."),
        ["Tomorrow Wednesday, the 30th of December you have one thing: Call the dentist at nine o'clock."]
    );
}

#[test]
fn only_an_answer_in_english_is_rewritten() {
    for s in [
        "Das Treffen ist um 21:15 Uhr im B\u{fc}ro mit 5 \u{b0}C drau\u{df}en.",
        "La reuni\u{f3}n es el Wed 30 Dec a las 09:00 con mucho gusto.",
    ] {
        assert_eq!(heard(s), [s], "{s}");
    }
}

/// Heard on a test machine: "Lunch with Asha twelve, zero, zero to one o'clock".
#[test]
fn the_first_time_of_a_span_is_a_time() {
    for (written, said) in [
        ("Lunch with Asha: 12:00 to 13:00.", "Lunch with Asha: noon to one o'clock in the afternoon."),
        ("Lunch with Asha 12:00 \u{2013} 13:00.", "Lunch with Asha noon \u{2013} one o'clock in the afternoon."),
        ("The gym, 10:00 to 11:30.", "The gym, ten o'clock to eleven thirty."),
        ("Open 9:00 - 5:00 here.", "Open nine o'clock - five o'clock here."),
    ] {
        assert_eq!(heard(written), [said], "{written}");
    }
    for as_it_is in [
        "Read John 3:16 and mix it 1:10.",
        "The video is 2:00 long.",
        "Set a timer for 5:00 minutes.",
        "The score was 3:00 for us.",
        "It is a ratio of 3:00 here.",
        "Use version 12:00 of it.",
        "Mix it 1:10 to be safe.",
    ] {
        assert_eq!(heard(as_it_is), [as_it_is]);
    }
}

#[test]
fn a_slash_is_an_or_only_between_the_words_of_a_choice() {
    for (written, said) in [
        ("Air scatters short light (blue/violet) much more.", "Air scatters short light blue or violet much more."),
        ("Ask him and/or her, he/she knows.", "Ask him and or her, he or she knows."),
        ("Answer yes/no, please.", "Answer yes or no, please."),
        ("Yes/no, he said, and turned it On/Off.", "Yes or no, he said, and turned it On or Off."),
    ] {
        assert_eq!(heard(written), [said], "{written}");
    }
    for as_it_is in [
        "Give 5 mg/kg of it.",
        "It costs 20 dollars/month here.",
        "That is 70 beats/minute at rest.",
        "Look in the src/aloud folder.",
        "It is on the origin/main branch.",
        "The type is text/html here.",
        "It is a black/white photo of a red/black tree.",
        "It goes over TCP/IP and it is on 24/7.",
    ] {
        assert_eq!(heard(as_it_is), [as_it_is]);
    }
}

#[test]
fn an_agenda_line_starts_with_a_time_but_a_ratio_does_not() {
    for line in ["- **12:00** — Lunch", "12:00 - Lunch", "12:00: Lunch", "• 12:00 – Lunch", "Morning\n12:00 — Lunch"] {
        assert!(crate::speech::say(line).0.contains("noon"), "{line}");
    }
    assert!(crate::speech::say("a ratio of 3:00").0.contains("3:00"));
}
