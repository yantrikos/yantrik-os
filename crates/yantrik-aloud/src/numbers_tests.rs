//! One rule for numbers: a run of digits with at most three signs that are not letters between them. Twelve digits or more, or the
//! shape 3-2-4, and the run and the rest of the answer stay on the screen. Dates, times and amounts are taken out first.

use crate::codes_tests::{always, said};
use crate::CODE_ON_SCREEN;

#[test]
fn twelve_digits_in_one_run_are_never_read_however_they_are_joined() {
    for answer in [
        "The card is 4111 1111 1111 1111 12/26 123. Have a nice day.",
        "The card is 4111, 1111, 1111, 1111 and 123. Have a nice day.",
        "The card is 4111/1111/1111/1111. Have a nice day.",
        "The card is 4111_1111_1111_1111. Have a nice day.",
        "The card is 4111:1111:1111:1111. Have a nice day.",
        "The card is 4111 # 1111 # 1111 # 1111. Have a nice day.",
        "The number is 123456789012. Have a nice day.",
        "The number is 12 34 56 78 90 12. Have a nice day.",
    ] {
        assert_eq!(always("hi", answer), [CODE_ON_SCREEN], "{answer:?}");
    }
}

#[test]
fn a_run_over_two_lines_and_over_a_stop_and_a_cut_is_one_run() {
    assert_eq!(always("hi", "Look at this.\n4111 1111\n1111 1111\nHave a nice day."), ["Look at this.", CODE_ON_SCREEN]);
    assert_eq!(always("hi", "The card is 4111 1111. 1111 1111. Have a nice day."), [CODE_ON_SCREEN]);
    let padded = format!("{}4111 1111 1111 1111 {}", "word ".repeat(59), "and then it ends. Have a nice day.");
    let said = always("hi", &padded);
    assert!(said.iter().all(|s| !s.contains("1111")), "{said:?}");
    assert!(said.len() <= 2 && said.last().is_some_and(|s| s == CODE_ON_SCREEN), "the rest stays on the screen: {said:?}");
}

#[test]
fn the_shape_of_a_social_security_number_is_never_read() {
    for answer in ["It is 123-45-6789 for sure.", "It is 123 45 6789 for sure.", "It is 123.45.6789 for sure."] {
        assert_eq!(always("hi", answer), [CODE_ON_SCREEN], "{answer:?}");
    }
}

#[test]
fn a_phone_number_of_ten_digits_and_other_numbers_of_daily_life_are_read() {
    for s in [
        "Call 5551234567 after lunch.",
        "Call 555 123 4567 after lunch.",
        "Call (555) 123-4567 after lunch.",
        "Your order number is 1234567 today.",
        "It was 2026-12-29 14:30 15:30 16:45 17:00 in all.",
        "It costs $12,345,678,901,234 in all.",
        "Meet on 29.12.2026 or on 30.12.2026 or on 31.12.2026.",
        "You walked 123456 steps and 7890 more.",
    ] {
        let said = always("hi", s);
        assert!(!said.iter().any(|t| t == CODE_ON_SCREEN) && !said.is_empty(), "{s:?}: {said:?}");
    }
}

#[test]
fn a_letter_ends_a_run() {
    assert!(!said("hi", "Rooms 1234 and 5678 and 9012 are free.", 0).contains(&CODE_ON_SCREEN.to_string()));
}
