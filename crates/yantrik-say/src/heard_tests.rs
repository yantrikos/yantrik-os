use super::*;

/// Numbers for the tests only. They are NOT measured: the real bar is `MEASURED_BAR`, filled from the
/// collection script's output on the test machine.
const BAR: Bar = Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4 };
const GOOD: Confidence = Confidence { avg_logprob: -0.2, no_speech_prob: 0.05 };

#[test]
fn until_a_bar_is_measured_nothing_spoken_is_taken() {
    assert!(MEASURED_BAR.is_none(), "the bar is measured on real recordings; nobody guesses it");
    assert_eq!(judge(MEASURED_BAR, Some(GOOD), true), None);
}

#[test]
fn a_transcript_is_sure_only_when_whole_scored_and_over_the_bar() {
    assert!(judge(Some(BAR), Some(GOOD), true).is_some());
    assert_eq!(judge(Some(BAR), Some(GOOD), false), None, "not one whole utterance");
    assert_eq!(judge(Some(BAR), None, true), None, "the engine gave no score");
    // On the bar is taken, a hair under it is not.
    assert!(judge(Some(BAR), Some(Confidence { avg_logprob: -0.5, no_speech_prob: 0.4 }), true).is_some());
    assert_eq!(judge(Some(BAR), Some(Confidence { avg_logprob: -0.51, no_speech_prob: 0.05 }), true), None);
    assert_eq!(judge(Some(BAR), Some(Confidence { avg_logprob: -0.2, no_speech_prob: 0.41 }), true), None);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(judge(Some(BAR), Some(Confidence { avg_logprob: bad, no_speech_prob: 0.05 }), true), None);
        assert_eq!(judge(Some(BAR), Some(Confidence { avg_logprob: -0.2, no_speech_prob: bad }), true), None);
    }
    // A bar that is itself not a number takes nothing.
    assert_eq!(judge(Some(Bar { min_avg_logprob: f32::NAN, ..BAR }), Some(GOOD), true), None);
    assert_eq!(judge(Some(Bar { max_no_speech_prob: f32::NAN, ..BAR }), Some(GOOD), true), None);
}

#[test]
fn a_transcript_is_made_into_the_typed_shape_and_no_more() {
    let c = |t: &str| clean(t);
    assert_eq!(c("Volume thirty.").as_deref(), Some("Volume thirty."));
    assert_eq!(c("Volume thirty five.").as_deref(), Some("Volume thirty-five."));
    assert_eq!(c("Set the volume to twenty one").as_deref(), Some("Set the volume to twenty-one"));
    assert_eq!(c("Brightness eighty percent.").as_deref(), Some("Brightness eighty%."));
    assert_eq!(c("Brightness eighty five percent.").as_deref(), Some("Brightness eighty-five%."));
    assert_eq!(c("Add oat milk, to my party list.").as_deref(), Some("Add oat milk to my party list."));
    assert_eq!(c("What's on my calendar tomorrow?").as_deref(), Some("What's on my calendar tomorrow"));
    assert_eq!(c("  Open Notes.  ").as_deref(), Some("Open Notes."));
    // Numbers are joined only in a level, never inside what is added to a list.
    assert_eq!(c("Add thirty five to my party list.").as_deref(), Some("Add thirty five to my party list."));
}

#[test]
fn more_than_one_sentence_is_not_one_command() {
    for t in [
        "Volume thirty. Lock my computer.",
        "Volume thirty! Lock my computer.",
        "Lock my computer? Volume thirty.",
        "Open notes? Yes.",
        "Hello.\nLock my computer.",
        "Volume 3.5",
        "",
        "   ",
        ".",
        "?",
    ] {
        assert_eq!(clean(t), None, "{t:?}");
    }
    // A comma that is not before "to my" stays, so no phrase fits it and the mind has it.
    assert_eq!(clean("Add milk, eggs to my shopping list.").as_deref(), Some("Add milk, eggs to my shopping list."));
    assert_eq!(clean("Volume thirty, lock my computer.").as_deref(), Some("Volume thirty, lock my computer."));
    // A question mark is dropped only from the calendar question.
    assert_eq!(clean("Can you lock my computer?").as_deref(), Some("Can you lock my computer?"));
    assert_eq!(clean("Open notes?").as_deref(), Some("Open notes?"));
}

#[test]
fn what_is_said_aloud_is_short_and_never_a_notes_text_on_a_shared_or_locked_screen() {
    let alone = Screen { locked: false, shared_or_recorded: false };
    let shared = Screen { locked: false, shared_or_recorded: true };
    let locked = Screen { locked: true, shared_or_recorded: false };
    assert_eq!(aloud(&Said::Plan { steps: &[("shell", "set_volume")], done: "Volume 30." }, alone).as_deref(), Some("Volume 30."));
    assert_eq!(aloud(&Said::Plan { steps: &[("shell", "lock")], done: "Locked." }, alone).as_deref(), Some("Locked."));
    // A note's text, or its title, is never read out: it is "Added." in the room, and nothing at all when locked or shared.
    let add = Said::Plan { steps: &[("notes", "open_note"), ("notes", "append")], done: "Added “oat milk” to “Party list”." };
    assert_eq!(aloud(&add, alone).as_deref(), Some("Added."));
    assert_eq!(aloud(&add, shared), None);
    assert_eq!(aloud(&add, locked), None);
    let open = Said::Plan { steps: &[("notes", "open_note"), ("shell", "open_app")], done: "“Work” is open." };
    assert_eq!(aloud(&open, alone).as_deref(), Some("Opened."));
    assert_eq!(aloud(&open, shared), None);
    // The calendar in full only when nothing is shared or recorded.
    let day = Said::Day("Tomorrow: Dentist at 9:00.");
    assert_eq!(aloud(&day, alone).as_deref(), Some("Tomorrow: Dentist at 9:00."));
    assert_eq!(aloud(&day, shared).as_deref(), Some("It is on your screen."));
    assert_eq!(aloud(&day, locked), None);
    // A step that stopped says only that, never the detail.
    assert_eq!(aloud(&Said::Stopped, alone).as_deref(), Some("I could not do that."));
    assert_eq!(aloud(&Said::Stopped, locked), None);
    // Nothing is said for a plan that is not one this module knows.
    assert_eq!(aloud(&Said::Plan { steps: &[("shell", "power_off")], done: "Off." }, alone), None);
    assert_eq!(aloud(&Said::Plan { steps: &[], done: "x" }, alone), None);
}

#[test]
fn a_line_added_by_voice_says_what_was_heard() {
    let said = heard_line("Add oat milk, to my party list.", "Added “oat milk” to “Party list”.");
    assert_eq!(said, "I heard “Add oat milk, to my party list”. Added “oat milk” to “Party list”.");
    assert!(heard_line("Add milk to my list", "Added “milk” to “list”.").starts_with("I heard “Add milk to my list”."));
}
