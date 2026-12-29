//! What is left out and what is spoken, as the person hears it: whole, letter by letter, or split anywhere.

use std::time::Duration;

use crate::fake::desk;
use crate::turn::Origin;
use crate::CODE_ON_SCREEN;

/// What is said for this answer to this question, with the answer given in the way `how` says.
fn said(question: &str, answer: &str, how: usize) -> Vec<String> {
    let (aloud, voice, _) = desk();
    let mut t = aloud.begin_turn(Origin::Spoken);
    t.question(question);
    let chars: Vec<char> = answer.chars().collect();
    match how {
        0 => t.push(answer),
        1 => chars.iter().for_each(|c| t.push(&c.to_string())),
        n => chars.chunks(n).for_each(|c| t.push(&c.iter().collect::<String>())),
    }
    t.finish();
    assert!(aloud.wait_until_still(Duration::from_secs(3)));
    let said = voice.said.lock().unwrap().clone();
    said
}

/// The same in every way the text can arrive.
fn always(question: &str, answer: &str) -> Vec<String> {
    let whole = said(question, answer, 0);
    for how in [1, 2, 3, 7] {
        assert_eq!(said(question, answer, how), whole, "{answer:?} in pieces of {how}");
    }
    whole
}

#[test]
fn what_a_person_says_in_ordinary_talk_is_spoken() {
    for s in [
        "December 29, 2026 is a Tuesday.",
        "It is in room 1204 today.",
        "Your flight UA 1234 leaves at noon.",
        "She was born in 1875 in Pune.",
        "It cost Rs 1500 in all.",
        "25 times 50 is 1250 exactly.",
        "Your order number is 1234567 today.",
        "Call 555-123-4567 after lunch.",
        "Call +91 98765 43210 after lunch.",
        "The source code is clean.",
        "The key is to rest well.",
        "The meeting is at 10:30 on Tuesday.",
        "You walked 12000 steps today.",
    ] {
        assert_eq!(always("what is up", s), [s], "{s}");
    }
}

#[test]
fn a_date_written_in_digits_is_spoken_as_a_date() {
    assert_eq!(always("when", "It is on 2026-12-29 at 14:45."), ["It is on 29 December 2026 at 14:45."]);
}

#[test]
fn a_secret_word_in_a_sentence_leaves_out_that_sentence_and_the_next_and_the_screen_is_named_once() {
    for word in [
        "password", "Password", "PASSWORD", "passwort", "passcode", "passphrase", "PIN", "pin", "OTP", "CVV", "CVC", "one-time", "verification",
        "security code", "combination", "recovery phrase", "Kennwort", "contraseña", "mot de passe", "पासवर्ड", "密码", "パスワード",
    ] {
        let said = always("tell me", &format!("The {word} is zebra. It is a long one. This is fine."));
        assert_eq!(said, [CODE_ON_SCREEN, "This is fine."], "{word}");
    }
}

#[test]
fn the_cases_of_the_spec_are_left_out() {
    for (question, answer) in [
        ("what is the wifi", "The wifi password for guests is bluehorse"),
        ("what is it", "Password:\nbluehorse\n"),
        ("what is it", "The PIN for the locker is 1984"),
        ("what is it", "Your PIN? It is 1984."),
        ("what is it", "The CVV is 123."),
        ("what is it", "The combination is 042."),
        ("what is it", "The locker code is 4821."),
        ("what is it", "The locker code is \u{664}\u{668}\u{662}\u{661}."),
        ("what is it", "The locker code is \u{96a}\u{96e}\u{968}\u{967}."),
        ("what is it", "The locker code is \u{ff14}\u{ff18}\u{ff12}\u{ff11}."),
        ("what is it", "Your locker opens with four eight two one."),
        ("what is my locker code", "It's 4821."),
        ("what is it", "The card is 4111 1111 1111 1111."),
        ("what is it", "The card is 4111-1111-1111-1111 and so on."),
        ("what is it", "The card is 4111111111111111 and so on."),
        ("what is it", "Send it to DE89 3704 0044 0532 0130 00 please."),
        ("what is it", "Send it to GB29NWBK60161331926819 please."),
    ] {
        assert_eq!(always(question, answer), [CODE_ON_SCREEN], "{answer:?}");
    }
}

#[test]
fn a_secret_word_in_the_question_keeps_the_whole_answer_on_the_screen() {
    for question in ["What is my password?", "tell me the PIN", "what is my one-time code", "show me the cvv"] {
        let said = always(question, "It is on a sticky note. Under the lamp. Next to the phone.");
        assert_eq!(said, [CODE_ON_SCREEN], "{question}");
    }
    assert_eq!(always("what is on my desk", "A lamp and a phone."), ["A lamp and a phone."]);
}

#[test]
fn a_sentence_after_the_two_left_out_is_spoken_again() {
    let said = always("hi", "The password is zebra. Do not tell. Then lunch is at noon. And tea at four.");
    assert_eq!(said, [CODE_ON_SCREEN, "Then lunch is at noon.", "And tea at four."]);
}

#[test]
fn a_value_in_the_sentence_after_code_is_left_out_though_the_first_was_spoken() {
    let said = always("hi", "The locker code is:\n4821.");
    assert_eq!(said, ["The locker code is:", CODE_ON_SCREEN]);
}
