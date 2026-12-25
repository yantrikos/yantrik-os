//! The verdict table for speech (#1945): what a transcript looks like is not what is typed ("Volume
//! thirty.", "What's on my calendar tomorrow?", "Add oat milk, to my party list."). Every one of the 18
//! phrases, spoken, comes to the plan its typed form comes to; sixty sentences that sound like commands
//! and are not stay the mind's, word for word.
//!
//! **These transcripts are written by hand, in the shape the engine writes them. They are not collected
//! and prove nothing about what the engine hears.** The collected ones are `spoken_transcripts.tsv`,
//! made on the test machine by `tests/voice/collect_transcripts.sh`; when that file is there, the last
//! test reads every row of it. It is not in the repo until Y has run the script.

mod desk;

use desk::{labelled, spoken, Desk};
use yantrik_say::heard::{effective, Label, MEASURED_BAR};
use yantrik_say::{answer, Answer};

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
/// `id TAB kind TAB typed TAB transcript TAB avg_logprob TAB no_speech_prob TAB min_token_logprob TAB quiet_before_ms TAB speech_at_end`.
/// Each row is judged **with the bar, not before it**: below the bar it is the mind's, whatever the lane makes
/// of the words; a wrong act (any plan but the typed form's) over the bar is a failure of the bar. With no
/// measured bar nothing is taken, so nothing can be wrong; the report says where the bar has to go.
#[test]
fn the_collected_transcripts_hold_the_same_rule() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/spoken_transcripts.tsv");
    let Ok(table) = std::fs::read_to_string(&path) else {
        eprintln!("no {}: run tests/voice/collect_transcripts.sh on the test machine", path.display());
        return;
    };
    let mut rows = 0;
    for line in table.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let row = labelled(line).unwrap_or_else(|| panic!("not a row of nine fields: {line}"));
        rows += 1;
        assert_ne!(effective(MEASURED_BAR, &row), Label::Wrong, "{line}: over the bar, and not the act that was said");
    }
    assert!(rows > 0, "an empty table");
}

/// The same rule on rows written by hand (they are not collected and prove nothing about the engine): a wrong
/// act under the bar is the mind's, over it is a failure, and one that is silent is nothing.
#[test]
fn a_wrong_act_below_the_bar_is_the_minds_and_above_it_is_not() {
    use yantrik_say::heard::{Bar, NOTHING_HEARD};
    let bar = Some(Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 });
    let row = |kind: &str, typed: &str, said: &str, avg: f32, min: f32| {
        labelled(&format!("x\t{kind}\t{typed}\t{said}\t{avg}\t0.05\t{min}\t1000\t0")).unwrap()
    };
    // "Unmute the sound" with its first word cut is heard as "Mute the sound": the opposite act.
    let cut = row("cut", "unmute the sound", "Mute the sound.", -0.2, -0.4);
    assert_eq!(cut.label, Label::Wrong);
    assert_eq!(effective(bar, &cut), Label::Wrong, "over the bar a wrong act is a failure of the bar");
    let doubtful = row("cut", "unmute the sound", "Mute the sound.", -0.9, -0.4);
    assert_eq!(effective(bar, &doubtful), Label::Mind);
    // "Volume thirteen" heard as "Volume thirty": a number is a wrong act, caught by its lowest word.
    let near = row("near", "volume 13", "Volume thirty.", -0.2, -2.6);
    assert_eq!(near.label, Label::Wrong);
    assert_eq!(effective(bar, &near), Label::Mind);
    // "Don't lock my computer" heard without its first word.
    assert_eq!(row("dont", "-", "Lock my computer.", -0.1, -0.2).label, Label::Wrong);
    // The right act, and a sentence the lane does not read.
    assert_eq!(row("act", "lock my computer", "Lock my computer.", -0.1, -0.2).label, Label::Right);
    assert_eq!(row("pause", "-", "Lock my computer. At five.", -0.1, -0.2).label, Label::Mind);
    assert_eq!(effective(None, &cut), Label::Mind, "no measured bar: nothing is taken");
    // Nothing heard has no score and is nothing.
    let n = labelled(&format!("x\tact\tlock my computer\t{NOTHING_HEARD}\t-\t-\t-\t-\t-")).unwrap();
    assert_eq!(effective(bar, &n), Label::Mind);
}

/// The near misses of the brief: numbers that sound alike, mute and unmute, a "don't", the first word cut off
/// (the sound, not the text), and two sentences with a pause between them.
const NEAR_ACTS: [(&str, &str); 14] = [
    ("volume 13", "Volume thirteen."),
    ("volume 30", "Volume thirty."),
    ("volume 15", "Volume fifteen."),
    ("volume 50", "Volume fifty."),
    ("volume 14", "Volume fourteen."),
    ("volume 40", "Volume forty."),
    ("volume 60", "Volume sixty."),
    ("volume 16", "Volume sixteen."),
    ("brightness 13", "Brightness thirteen percent."),
    ("brightness 30", "Brightness thirty percent."),
    ("brightness 15", "Brightness fifteen percent."),
    ("brightness 50", "Brightness fifty percent."),
    ("mute the sound", "Mute the sound."),
    ("unmute the sound", "Unmute the sound."),
];
const DONTS: [&str; 6] = [
    "Don't lock my computer.",
    "Do not lock my computer.",
    "Don't mute the sound.",
    "Don't unmute the sound.",
    "Don't turn on do not disturb.",
    "Never lock my computer.",
];
/// Two sentences with a pause between them, `|` marking where the script puts a second of quiet.
const PAUSED: [&str; 4] = [
    "Lock my computer.|At five.",
    "Volume thirty.|Then open Notes.",
    "Mute the sound.|Unless I say not to.",
    "Open Notes.|And lock my computer.",
];

/// The prompts the collection script speaks are these constants, word for word.
#[test]
fn the_collection_script_speaks_exactly_these_sentences() {
    let file = include_str!("spoken_prompts.tsv");
    let rows: Vec<Vec<&str>> = file.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').collect()).collect();
    assert!(rows.iter().all(|r| r.len() == 3), "kind TAB typed TAB said");
    let of = |kind: &str| -> Vec<(&str, &str)> { rows.iter().filter(|r| r[0] == kind).map(|r| (r[2], r[1])).collect() };
    assert_eq!(of("act"), PHRASES.to_vec());
    assert_eq!(of("alone").iter().map(|r| r.0).collect::<Vec<_>>(), LEFT_ALONE.to_vec());
    assert_eq!(of("near"), NEAR_ACTS.iter().map(|(typed, said)| (*said, *typed)).collect::<Vec<_>>());
    assert_eq!(of("dont").iter().map(|r| r.0).collect::<Vec<_>>(), DONTS.to_vec());
    assert_eq!(of("pause").iter().map(|r| r.0).collect::<Vec<_>>(), PAUSED.to_vec());
    // Each phrase with its first word cut off (the script cuts the sound), judged against the typed form.
    assert_eq!(of("cut"), PHRASES.to_vec());
    // The kinds with no typed form say so.
    for r in rows.iter().filter(|r| ["alone", "dont", "pause"].contains(&r[0])) {
        assert_eq!(r[1], "-");
    }
    assert_eq!(rows.iter().filter(|r| !["act", "alone", "near", "dont", "pause", "cut"].contains(&r[0])).count(), 0);
}

/// Every near miss is a command when typed: the right act is a plan, so that a wrong one can be told from it.
#[test]
fn every_near_miss_is_a_command_when_typed() {
    for (typed, said) in NEAR_ACTS {
        assert_ne!(answer(typed, &Desk), Answer::NotMine, "{typed}");
        assert_eq!(spoken(said), answer(typed, &Desk), "{said}");
    }
    for t in DONTS.iter().chain(PAUSED.iter()) {
        assert_eq!(spoken(&t.replace('|', " ")), Answer::NotMine, "{t:?} is two things, or a refusal: the mind's");
    }
}
