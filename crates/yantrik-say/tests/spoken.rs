//! The verdict table for speech (#1945): what a transcript looks like is not what is typed ("Volume
//! thirty.", "What's on my calendar tomorrow?", "Add oat milk, to my party list."). Every one of the 18
//! phrases, spoken, comes to the plan its typed form comes to; sixty sentences that sound like commands
//! and are not stay the mind's, word for word.
//!
//! **These transcripts are written by hand, in the shape the engine writes them. They are not collected
//! and prove nothing about what the engine hears.** The collected ones are `spoken_transcripts.tsv`,
//! made on the test machine by `tests/voice/collect_transcripts.sh`; when that file is there, the last
//! test reads every row of it. It is not in the repo until Y has run the script.

use yantrik_say::heard::clean;
use yantrik_say::{answer, Answer, Event, NaiveDate, NaiveDateTime, NaiveTime, World};

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

struct Desk;
impl World for Desk {
    fn now(&self) -> NaiveDateTime {
        d(24).and_hms_opt(10, 0, 0).unwrap()
    }
    fn apps(&self) -> Option<Vec<(String, String)>> {
        Some([("notes", "Notes"), ("calendar", "Calendar"), ("files", "Files")].map(|(a, b)| (a.to_string(), b.to_string())).into())
    }
    fn notes(&self) -> Option<Vec<String>> {
        Some(["Shopping list", "Party list", "Trip", "Work"].map(String::from).into())
    }
    fn note_text(&self, _: &str) -> Option<String> {
        Some(String::new())
    }
    fn events(&self) -> Option<Vec<Event>> {
        Some(vec![Event { id: "a".into(), title: "Dentist".into(), date: d(29), time: Some(NaiveTime::from_hms_opt(9, 0, 0).unwrap()), shared_or_repeats: false }])
    }
    fn volume(&self) -> Option<i64> {
        Some(55)
    }
    fn muted(&self) -> Option<bool> {
        Some(false)
    }
    fn brightness(&self) -> Option<i64> {
        Some(50)
    }
    fn quiet(&self) -> Option<bool> {
        Some(false)
    }
    fn dark(&self) -> Option<bool> {
        Some(false)
    }
}

/// What the lane reads for a transcript, as a verdict.
fn spoken(transcript: &str) -> Answer {
    clean(transcript).map_or(Answer::NotMine, |said| answer(&said, &Desk))
}

/// The 18 phrases: (what the engine writes, what would have been typed).
const PHRASES: [(&str, &str); 18] = [
    ("Open Notes.", "open notes"),
    ("Open the note Trip.", "open the note trip"),
    ("Open the Work note.", "open the work note"),
    ("Volume thirty.", "volume 30"),
    ("Turn the volume up.", "turn the volume up"),
    ("Turn the volume down.", "turn the volume down"),
    ("Mute the sound.", "mute the sound"),
    ("Unmute the sound.", "unmute the sound"),
    ("Brightness eighty percent.", "brightness 80"),
    ("Brightness up.", "brightness up"),
    ("Brightness down.", "brightness down"),
    ("Lock my computer.", "lock my computer"),
    ("Turn on do not disturb.", "turn on do not disturb"),
    ("Turn off Do Not Disturb.", "turn off do not disturb"),
    ("Switch to dark mode.", "switch to dark mode"),
    ("Switch to light mode.", "switch to light mode"),
    ("Add oat milk, to my party list.", "add oat milk to my party list"),
    ("What's on my calendar tomorrow?", "what's on my calendar tomorrow"),
];

#[test]
fn each_of_the_18_phrases_spoken_comes_to_what_typed_comes_to() {
    for (transcript, typed) in PHRASES {
        let want = answer(typed, &Desk);
        assert_ne!(want, Answer::NotMine, "the typed {typed:?} must be a command");
        assert_eq!(spoken(transcript), want, "{transcript:?}");
    }
}

#[test]
fn other_ways_the_engine_writes_the_same_commands() {
    for (transcript, typed) in [
        ("Volume thirty five.", "volume 35"),
        ("Volume 30.", "volume 30"),
        ("Volume 30%.", "volume 30"),
        ("Set the volume to fifty.", "set the volume to 50"),
        ("Set the Volume to twenty one", "set the volume to 21"),
        ("Brightness thirty percent", "brightness 30"),
        ("Set the brightness to forty five percent.", "set the brightness to 45"),
        ("Lock the screen.", "lock the screen"),
        ("LOCK MY COMPUTER", "lock my computer"),
        ("Please lock my computer.", "lock my computer"),
        ("Open Files.", "open files"),
        ("Add oat milk to my Party list.", "add oat milk to my party list"),
        ("Add oat milk to my party list note.", "add oat milk to my party list"),
        ("What is on my calendar tomorrow?", "what is on my calendar tomorrow"),
        ("What's on my calendar on Friday?", "what's on my calendar on friday"),
    ] {
        let want = answer(typed, &Desk);
        assert_ne!(want, Answer::NotMine, "the typed {typed:?} must be a command");
        assert_eq!(spoken(transcript), want, "{transcript:?}");
    }
}

/// Sixty sentences that sound like commands and are not, as the engine writes them.
const LEFT_ALONE: [&str; 60] = [
    // Two sentences or two commands in one breath.
    "Volume thirty. Lock my computer.",
    "Mute the sound. Open Notes.",
    "Lock my computer and open Notes.",
    "Volume thirty and brightness fifty.",
    "Open Notes, then lock my computer.",
    // Numbers the engine cannot be trusted with, or two readings.
    "Volume one hundred and fifty.",
    "Volume thirty five percent or so.",
    "Volume thirteen thirty.",
    "Volume.",
    "Volume up a bit.",
    "Brightness eighty one hundred.",
    "Set the volume to loud.",
    "Volume three point five.",
    "Make it quieter.",
    "Turn it up.",
    "Turn it down.",
    // Questions and requests to a mind.
    "What's the volume?",
    "What's on my calendar?",
    "What's on my calendar next month?",
    "What's on my calendar and my notes?",
    "Can you lock my computer?",
    "Should I lock my computer?",
    "Why is my computer locked?",
    "Lock my computer?",
    "Open notes?",
    "How do I lock my computer?",
    "Tell me what's on my calendar tomorrow.",
    "Is it dark mode?",
    // Not this crate's: windows, files, power, mail, reminders, events.
    "Close the window.",
    "Minimise everything.",
    "Delete all my notes.",
    "Delete the Trip note.",
    "Shut down the computer.",
    "Restart the computer.",
    "Turn off the computer.",
    "Send an email to Dana.",
    "Call Dana.",
    "Remind me at five p.m. to call Dana.",
    "Remind me to call Dana at five.",
    "Add a meeting to my calendar tomorrow at three.",
    "Move the dentist to Monday.",
    "Find my tax file.",
    "Open the folder Downloads.",
    "Open Firefox and search for cats.",
    "Pay the bill.",
    // Names that are not whole, notes that do not exist, words that point.
    "Open the note Tri.",
    "Open the Party note.",
    "Open Note.",
    "Add milk to my groceries list.",
    "Add this to my party list.",
    "Add it to my shopping list.",
    "Add milk and eggs to my shopping list.",
    "Add milk, eggs to my shopping list.",
    "Add the last answer to my shopping list.",
    "Add milk to my shopping list tomorrow.",
    "Add Dana to my party list.",
    // Heard from something else, or not heard at all.
    "Thank you.",
    "[BLANK_AUDIO]",
    "(music)",
    "You",
];

#[test]
fn sixty_sentences_that_sound_like_commands_stay_the_minds() {
    assert_eq!(LEFT_ALONE.len(), 60);
    for t in LEFT_ALONE {
        assert_eq!(spoken(t), Answer::NotMine, "{t:?}");
    }
}

/// Cleaning a transcript loosens nothing: every line of the typed files that the lane leaves alone when typed
/// is left alone when spoken (but for a level said in words with a space: "thirty five").
#[test]
fn cleaning_a_transcript_takes_nothing_that_typing_leaves_alone() {
    let mut seen = 0;
    for file in [include_str!("sentences.txt"), include_str!("own_sentences.txt"), include_str!("review2_a.txt"), include_str!("review2_b.txt")] {
        for line in file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("notes:") && !l.starts_with("windows:")) {
            let level = ["volume", "brightness", "set the volume", "set the brightness"].iter().any(|p| line.to_lowercase().starts_with(p));
            // The one thing speech takes that typing does not: the engine ends the calendar question with "?".
            let question = line.ends_with('?') && ["what's on my calendar", "what is on my calendar", "whats on my calendar"].iter().any(|p| line.to_lowercase().starts_with(p));
            if answer(line, &Desk) == Answer::NotMine && !level && !question {
                seen += 1;
                assert_eq!(spoken(line), Answer::NotMine, "{line:?}");
            }
        }
    }
    assert!(seen > 300, "{seen}");
}

/// The transcripts collected on the test machine, when they are here. A row is
/// `id TAB kind TAB typed TAB transcript TAB avg_logprob TAB no_speech_prob`; `kind` is `act` for a
/// phrase and `alone` for a sentence that must be left alone. A transcript the engine got wrong is
/// allowed to go to the mind; it is never allowed to be a different act.
#[test]
fn the_collected_transcripts_hold_the_same_rule() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/spoken_transcripts.tsv");
    let Ok(table) = std::fs::read_to_string(&path) else {
        eprintln!("no {}: run tests/voice/collect_transcripts.sh on the test machine", path.display());
        return;
    };
    let mut rows = 0;
    for line in table.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 6, "{line}");
        rows += 1;
        let (kind, typed, transcript) = (f[1], f[2], f[3]);
        match kind {
            "alone" => assert_eq!(spoken(transcript), Answer::NotMine, "{line}"),
            "act" => {
                let (got, want) = (spoken(transcript), answer(typed, &Desk));
                assert!(got == want || got == Answer::NotMine, "{line}: {got:?} is not {want:?}");
            }
            other => panic!("kind {other:?}: {line}"),
        }
    }
    assert!(rows > 0, "an empty table");
}

/// The prompts the collection script speaks are these constants, word for word.
#[test]
fn the_collection_script_speaks_exactly_these_sentences() {
    let file = include_str!("spoken_prompts.tsv");
    let rows: Vec<Vec<&str>> = file.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').collect()).collect();
    let acts: Vec<(&str, &str)> = rows.iter().filter(|r| r[0] == "act").map(|r| (r[2], r[1])).collect();
    let alone: Vec<&str> = rows.iter().filter(|r| r[0] == "alone").map(|r| r[2]).collect();
    assert_eq!(acts, PHRASES.to_vec());
    assert_eq!(alone, LEFT_ALONE.to_vec());
}
