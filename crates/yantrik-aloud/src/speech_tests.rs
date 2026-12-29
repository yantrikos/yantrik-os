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

#[test]
fn only_an_answer_in_english_is_rewritten() {
    for s in [
        "Das Treffen ist um 21:15 Uhr im B\u{fc}ro mit 5 \u{b0}C drau\u{df}en.",
        "La reuni\u{f3}n es el Wed 30 Dec a las 09:00 con mucho gusto.",
    ] {
        assert_eq!(heard(s), [s], "{s}");
    }
}
