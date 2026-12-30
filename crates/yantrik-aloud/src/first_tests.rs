use super::first::*;

const LONG: &str = "Your calendar for today has three meetings, the first one starts at nine and the last one ends at four.";

#[test]
fn a_long_first_sentence_is_two_parts_cut_at_its_first_comma_after_twenty_characters() {
    let parts = first_parts(LONG);
    assert_eq!(parts, ["Your calendar for today has three meetings,", "the first one starts at nine and the last one ends at four."]);
}

#[test]
fn a_colon_or_a_dash_cuts_as_a_comma_does_and_the_dash_goes_with_neither_part() {
    assert_eq!(first_parts("Here is what I found in your notes: a list of the things you wanted to do this week.").len(), 2);
    let parts = first_parts("Here is what I found in your notes \u{2014} a list of the things you wanted to do this week.");
    assert_eq!(parts, ["Here is what I found in your notes", "a list of the things you wanted to do this week."]);
}

#[test]
fn a_short_sentence_or_one_with_nothing_to_cut_at_is_one_part() {
    assert_eq!(first_parts("It is nine, and the sun is up."), ["It is nine, and the sun is up."]);
    let plain = "Your calendar for today has three meetings and the first one starts at nine and the last one ends at four";
    assert_eq!(first_parts(plain), [plain]);
    // A comma inside a number is no comma, a hyphen inside a word is no dash, and a comma before twenty characters is passed over.
    let numbers = "The total comes to 1,250 dollars for the well-known firm, which is more than last year.";
    assert_eq!(first_parts(numbers), ["The total comes to 1,250 dollars for the well-known firm,", "which is more than last year."]);
    let early = "Well, your calendar for today is empty and nothing else is planned for the whole day.";
    assert_eq!(first_parts(early), [early]);
}

#[test]
fn a_cut_that_leaves_nothing_after_it_is_no_cut_and_no_word_is_lost() {
    let ends = "Your calendar for today has three meetings that start at nine and end at four,";
    assert_eq!(first_parts(ends), [ends]);
    for text in [LONG, "Here is what I found in your notes: a list of the things you wanted to do this week."] {
        let said = first_parts(text).join(" ");
        let words = |t: &str| t.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(words(&said), words(text));
    }
}

#[test]
fn a_dash_or_a_comma_between_two_digits_is_no_place_to_cut() {
    let years = "The budget of the whole group stood at a steady level over 2019\u{2013}2021 and then it fell by a third.";
    assert_eq!(first_parts(years), [years]);
    let range = "The budget of the whole group stood at a steady level over 2019-2021 and then it fell by a third.";
    assert_eq!(first_parts(range), [range]);
    let sum = "The total for the whole group comes to exactly 1,250 dollars and then the rest follows on later.";
    assert_eq!(first_parts(sum), [sum]);
    // Between words they still cut, and a spaced dash too.
    assert_eq!(first_parts("The budget of the whole group stood at a steady level \u{2013} and then it fell by a third.").len(), 2);
}
