//! What notes, files and memory are read aloud, so the judge is the only guard (#2179, round 2, point 4): measured on real sentences.
use crate::codes::hidden;

fn held(text: &str) -> bool {
    hidden("", text, text)
}

/// Sentences a person hears every day: they stay spoken.
const SPOKEN: &[&str] = &[
    "It needs 5 GB of free space.",
    "The meeting is at 3pm on Friday.",
    "Take vitamin B12 with breakfast.",
    "Print it on A4 paper.",
    "COVID-19 changed the year.",
    "She bought an iPhone 15 last week.",
    "The new laptop has an M2 chip.",
    "Water is H2O.",
    "It is the 2nd of March.",
    "Your 1st appointment is at 9:30am.",
    "The file is 250MB and the video is 1080p.",
    "Run it with Python3 or Node 18.",
    "Gate 12 closes at 7:30 tonight.",
    "The alarm is set for 7:30 every morning.",
    "The door is 3 feet wide.",
    "Pick the key points from the 4 pages.",
    "It is 21 degrees in Paris, 5G coverage is good.",
    "The garage is open from 8 to 6.",
    "Order 2 pizzas and 3 salads for the 4 of us.",
    "Meet at Q3 planning, room B4, floor 2.",
    "Wi-Fi 6 is faster than Wi-Fi 5.",
    "The recipe needs 100ml of milk and 2kg of flour.",
    "Remember the 3D printer and the USB-C cable.",
    "The router is in the hall cupboard.",
    "The safe place is the top shelf.",
    "He logged in this morning and read the news.",
    "The secret of good bread is patience.",
    "Her username on the forum is a joke.",
    "Flight 215 leaves from Gate 14, seat 7.",
];

/// What looks like a secret: held back, in every place.
const HELD: &[&str] = &[
    "The new one is k8x2m9qz.",
    "Use a7f3k9x2 to sign in.",
    "It says hunter2 on the sticky note.",
    "The token is x9Kd82mQpL.",
    "The secret is 4821.",
    "Your login is jsmith92 and it works.",
    "The username is maria1987.",
    "My secret: blue horse 5521.",
    "The door opens with 4821.",
    "Gate code 4 8 2 1 for the building.",
    "The alarm is 1 9 7 3.",
    "The safe is 3 4 5.",
    "The locker takes 3 7 1.",
    "The router has 192.168.1.1 on it.",
    "The wifi is at 5521 5521.",
    "The garage opens with 8 1 4 2.",
    // Other languages of the lists.
    "Die Haustür öffnet sich mit 4821.",
    "El secreto es 4821.",
    "Le login est jsmith92 pour le portail.",
    "La alarma es 1 9 7 3.",
    "Der Benutzername ist maria1987.",
    "La puerta del garaje usa 4 8 2 1.",
    "Das Passwort für den Tresor ist 482.",
    "Le coffre fort s'ouvre avec 4821.",
];

#[test]
fn every_day_sentences_with_letters_and_digits_stay_spoken() {
    for s in SPOKEN {
        assert!(!held(s), "held back, and it is an ordinary sentence: {s}");
    }
}

#[test]
fn what_looks_like_a_secret_is_held_back_wherever_it_stands() {
    for s in HELD {
        assert!(held(s), "spoken, and it holds a secret: {s}");
    }
}

#[test]
fn a_mixed_word_is_held_back_without_a_word_of_warning_before_it() {
    assert!(held("Here it is: x7k9q2."));
    assert!(held("It reads Zk93mQ8w when you look."));
    assert!(!held("It reads 3pm when you look."));
}

#[test]
fn the_weak_words_of_the_secret_family_need_a_value_beside_them() {
    assert!(!held("This is a secret between friends."));
    assert!(!held("The login page is blue."));
    assert!(held("The login for the site is 8841."));
    assert!(held("What is the secret? It is 8841."));
}

#[test]
fn short_mixed_values_and_explicit_logins_stay_private() {
    for text in ["a7q4", "7a4q", "Login: tealcactus.", "Your username is orchard.", "489 opens the garage.", "Use 491 for the door."] {
        assert!(held(text), "{text}");
    }
    for text in ["Flight 215, Gate 14", "The login page is blue.", "Her username on the forum is a joke."] {
        assert!(!held(text), "{text}");
    }
}
