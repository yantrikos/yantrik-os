use crate::codes::hides_a_code;

#[test]
fn what_looks_like_a_card_an_account_a_code_or_a_pin_is_left_out() {
    for s in [
        "Your code is 482913.",
        "The card number is 4111 1111 1111 1111.",
        "The card is 4111-1111-1111-1111 and it expires soon.",
        "Account 12345678 is open.",
        "Call 9876543210 now.",
        "The PIN is 4829.",
        "Your locker number is 4821 today.",
        "The password is hunter2.",
        "Password: correct horse battery staple.",
        "Your code: ab12",
        "The key is xK3-9fQ.",
        "the pin = 12",
        "A code of 12 34 56 arrived.",
    ] {
        assert!(hides_a_code(s), "{s}");
    }
}

#[test]
fn years_times_dates_prices_and_amounts_with_their_unit_are_spoken() {
    for s in [
        "It is 2026 already.",
        "The meeting is at 10:30 on 2026-12-29.",
        "It is on 29/12/2026 at 14:45.",
        "That costs $1500.",
        "That costs \u{20b9}12,500 in all.",
        "It is 1500 dollars.",
        "You walked 12000 steps today.",
        "The file is 5000 MB.",
        "It is 20000km away.",
        "Humidity is 85% and it is 31 degrees.",
        "Call me at 5 or at 6, ok?",
        "Enter your password in the box.",
        "The password manager is open.",
        "That is the key point.",
        "Press the code button.",
    ] {
        assert!(!hides_a_code(s), "{s}");
    }
}
