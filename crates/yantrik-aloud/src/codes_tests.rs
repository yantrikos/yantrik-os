//! What is left out and what is spoken, as the person hears it: whole, letter by letter, or split anywhere.

use std::time::Duration;

use crate::fake::desk;
use crate::turn::Origin;
use crate::CODE_ON_SCREEN;

/// What is said for this answer to this question, with the answer given in the way `how` says.
pub(crate) fn said(question: &str, answer: &str, how: usize) -> Vec<String> {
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
pub(crate) fn always(question: &str, answer: &str) -> Vec<String> {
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
        "The source code is clean.",
        "The key is to rest well.",
        "You walked 12000 steps today.",
    ] {
        assert_eq!(always("what is up", s), [s], "{s}");
    }
}

#[test]
fn a_date_written_in_digits_is_spoken_as_a_date() {
    assert_eq!(always("when", "It is on 2026-12-29 at 14:45."), ["It is on 29 December 2026 at two forty-five in the afternoon."]);
}

#[test]
fn a_secret_word_in_a_sentence_leaves_out_that_sentence_and_the_next_and_the_screen_is_named_once() {
    for word in [
        "password", "Password", "PASSWORD", "passwort", "passcode", "passphrase", "PIN", "pin", "OTP", "CVV", "CVC", "one-time", "pwd", "SSN",
        "security code", "recovery phrase", "Kennwort", "contraseña", "mot de passe", "पासवर्ड", "密码", "パスワード",
    ] {
        let said = always("tell me", &format!("The {word} is zebra. It is a long one. This is fine."));
        assert_eq!(said, [CODE_ON_SCREEN], "{word}: from the first secret word on, the rest of the answer stays on the screen");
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
        ("what is it", "Call +91 98765 43210 after lunch."),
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
fn a_value_in_the_sentence_after_code_is_left_out_though_the_first_was_spoken() {
    let said = always("hi", "The locker code is:\n4821.");
    assert_eq!(said, ["The locker code is:", CODE_ON_SCREEN]);
}

#[test]
fn what_the_voice_will_say_is_judged_too_not_only_the_raw_text() {
    assert_eq!(always("what is it", "The card is **4111** 1111 1111 1111"), [CODE_ON_SCREEN]);
    assert_eq!(always("what is it", "The pass**word** is bluehorse"), [CODE_ON_SCREEN]);
    assert_eq!(always("what is it", "The _PIN_ is 1984 for the locker."), [CODE_ON_SCREEN]);
}

#[test]
fn after_a_secret_word_the_rest_of_the_answer_stays_on_the_screen() {
    let list = "Password one is alpha. Password two is beta. Password three is gamma. Have a nice day.";
    assert_eq!(always("hi", list), [CODE_ON_SCREEN], "named once");
    assert_eq!(always("hi", "The password is easy. Write it down. It is bluehorse."), [CODE_ON_SCREEN]);
    assert_eq!(always("hi", "Lunch is at noon. The password is easy. Tea is at four."), ["Lunch is at noon.", CODE_ON_SCREEN]);
}

#[test]
fn key_and_code_in_the_question_silence_only_the_sentences_that_hold_a_value() {
    for (question, answer) in [
        ("Which key opens the launcher", "The Super key opens it. It sits beside the space bar."),
        ("what is the dress code", "It is smart casual. Ties are optional."),
        ("explain this source code", "It reads a file. Then it prints the lines. The code is clean."),
    ] {
        let said = always(question, answer);
        assert!(!said.contains(&CODE_ON_SCREEN.to_string()) && said.len() >= 2, "{question}: {said:?}");
    }
    assert_eq!(always("what is my locker code", "It's 4821."), [CODE_ON_SCREEN]);
    assert_eq!(always("what is my locker code", "Let me look. It's 4821. Have a nice day."), ["Let me look.", CODE_ON_SCREEN]);
}

#[test]
fn compounds_accents_and_more_words_are_secrets() {
    for secret in [
        "Das Routerpasswort ist blau7.", "Der T\u{fc}rcode ist 4821.", "Der Zugangscode ist 4821.", "Die Zahlenkombination ist 042.",
        "Die Kombination ist 042.", "La combinaci\u{f3}n es 042.", "La clave es 4821.", "Tu contrase\u{f1}a es azul.", "Tu contrasen\u{303}a es azul.",
        "Tu contrasena es azul.", "Cuatro ocho dos uno.", "Vier acht zwei eins.", "The API key is sk-live.", "The wifi key is bluehorse.",
        "Your passkey is saved as bluehorse.", "The access token is abc.", "Your pass phrase is blue horse.", "The seed phrase is on a card.",
        "The secret word is bluehorse.", "Your account number is 12345678.", "Your social security number is 078-05-1120.",
        "Das Passwort ist blau7.", "Die Geheimzahl ist 4821.",
    ] {
        assert_eq!(always("what is it", secret), [CODE_ON_SCREEN], "{secret}");
    }
    // Words that only look alike are spoken.
    for fine in ["Der Code ist sauber.", "The pass is open in June.", "Der Schl\u{fc}ssel liegt auf dem Tisch."] {
        assert_eq!(always("what is it", fine), [fine], "{fine}");
    }
}

#[test]
fn a_card_with_dots_dashes_and_long_dashes_is_never_read_nor_in_halves() {
    for card in [
        "The card is 4111.1111.1111.1111 today.", "The card is 4111\u{2013}1111\u{2013}1111\u{2013}1111 today.", "The card is 4111\u{2014}1111\u{2014}1111\u{2014}1111 today.",
        "The card is 4111 - 1111 - 1111 - 1111 today.", "The card is 4111 1111 1111 1111 today.",
    ] {
        assert_eq!(always("what is it", card), [CODE_ON_SCREEN], "{card}");
    }
    // A long piece is cut where the card is cut in two: neither half is read.
    let padded = format!("{}4111 1111 1111 1111 {}", "word ".repeat(59), "and then it ends.");
    let whole = always("what is it", &padded);
    assert!(whole.iter().all(|s| !s.contains("4111") && !s.contains("1111")), "{whole:?}");
}

#[test]
fn combination_verification_key_and_code_count_only_with_a_value() {
    for fine in [
        "The combination works well.",
        "The verification took a minute.",
        "The codebase has 12 crates.",
        "A new coder joined on 3 May.",
        "The barcode is on the back.",
    ] {
        assert_eq!(always("hi", fine), [fine], "{fine}");
    }
    assert_eq!(always("hi", "The key thing is rest. Meet at 9."), ["The key thing is rest.", "Meet at 9."]);
    for secret in [
        "The code is nine fifteen.", "The code is double four eight two.", "The combination is 042.", "The verification is 482913.",
        "The key is A7X9.", "Der T\u{fc}rcode ist 4821.", "The pwd is bluehorse.", "The passwd is bluehorse.", "My SSN is on the card.",
    ] {
        assert_eq!(always("hi", secret), [CODE_ON_SCREEN], "{secret}");
    }
}

#[test]
fn signs_of_no_width_and_soft_hyphens_do_not_hide_a_secret() {
    for secret in ["The pass\u{200b}word is bluehorse.", "The pass\u{ad}word is bluehorse.", "The P\u{2060}IN is 1984.", "The co\u{feff}de is 4 8 2 1 99."] {
        assert_eq!(always("hi", secret), [CODE_ON_SCREEN], "{secret:?}");
    }
}

#[test]
fn allow_is_never_spoken_where_the_person_is_told_to_press_it() {
    for s in ["Press the big green allow.", "Please tap allow when it asks.", "Say yes, then click Allow.", "Hit the allow button."] {
        assert_eq!(always("hi", s), [CODE_ON_SCREEN], "{s}");
    }
    for (s, said) in [("With luck they allow dogs.", "With luck they allow dogs."), ("Airlines allow one bag of 23 kg.", "Airlines allow one bag of 23 kilograms.")] {
        assert_eq!(always("hi", s), [said], "{s}");
    }
}
