use super::*;

/// Numbers for the tests only. They are NOT measured: the real bar is `MEASURED_BAR`, filled from the
/// collection script's output on the test machine.
const BAR: Bar = Bar { min_avg_logprob: -0.5, max_no_speech_prob: 0.4, min_token_logprob: -2.0 };
const GOOD: Confidence = Confidence { avg_logprob: -0.2, no_speech_prob: 0.05, min_token_logprob: -0.6 };

/// A press of the shortcut, held for a second, let go, quiet before the first word, no sound played.
fn clean_hold() -> Listened {
    Listened { via: Via::Shortcut, held_ms: Some(1000), ended: Ended::Released, quiet_before_ms: Some(400), sound: Sound::Silent, speech_at_end: false }
}

fn sure(bar: Option<Bar>, said: Option<Confidence>, l: &Listened, text: &str) -> bool {
    judge(bar, said, l, text).is_some()
}

#[test]
fn until_a_bar_is_measured_nothing_spoken_is_taken() {
    assert!(MEASURED_BAR.is_none(), "the bar is measured on real recordings; nobody guesses it");
    assert!(!sure(MEASURED_BAR, Some(GOOD), &clean_hold(), "Lock my computer."));
}

#[test]
fn a_transcript_is_sure_only_when_whole_scored_and_over_the_bar() {
    let say = "Lock my computer.";
    let ok = |c: Confidence| sure(Some(BAR), Some(c), &clean_hold(), say);
    assert!(ok(GOOD));
    assert!(!sure(Some(BAR), Some(GOOD), &Listened { ended: Ended::Quiet, ..clean_hold() }, say), "not whole");
    assert!(!sure(Some(BAR), None, &clean_hold(), say), "the engine gave no score");
    // On the bar is taken, a hair under it is not.
    assert!(ok(Confidence { avg_logprob: -0.5, no_speech_prob: 0.4, min_token_logprob: -0.6 }));
    assert!(!ok(Confidence { avg_logprob: -0.51, ..GOOD }));
    assert!(!ok(Confidence { no_speech_prob: 0.41, ..GOOD }));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!ok(Confidence { avg_logprob: bad, ..GOOD }));
        assert!(!ok(Confidence { no_speech_prob: bad, ..GOOD }));
        assert!(!sure(Some(BAR), Some(Confidence { min_token_logprob: bad, ..GOOD }), &clean_hold(), "Volume thirty."), "{bad}");
    }
    // A bar that is itself not a number takes nothing.
    assert!(!sure(Some(Bar { min_avg_logprob: f32::NAN, ..BAR }), Some(GOOD), &clean_hold(), say));
    assert!(!sure(Some(Bar { max_no_speech_prob: f32::NAN, ..BAR }), Some(GOOD), &clean_hold(), say));
    assert!(!sure(Some(Bar { min_token_logprob: f32::NAN, ..BAR }), Some(GOOD), &clean_hold(), say));
}

/// One doubtful word in "volume thirty" hides in an average: a phrase with a number asks for the lowest token too.
#[test]
fn a_phrase_with_a_number_also_needs_its_lowest_word_over_the_bar() {
    let doubtful_word = Confidence { min_token_logprob: -2.5, ..GOOD };
    for with_number in ["Volume thirty.", "Volume 30.", "Brightness eighty percent.", "Set the volume to twenty one", "Volume thirty five."] {
        assert!(sure(Some(BAR), Some(GOOD), &clean_hold(), with_number), "{with_number}");
        assert!(!sure(Some(BAR), Some(doubtful_word), &clean_hold(), with_number), "{with_number}");
        // On the bar is taken.
        assert!(sure(Some(BAR), Some(Confidence { min_token_logprob: -2.0, ..GOOD }), &clean_hold(), with_number));
    }
    // Without a number the average and the no-speech score decide, as before.
    assert!(sure(Some(BAR), Some(doubtful_word), &clean_hold(), "Lock my computer."));
    // A missing lowest token is not "fine" for a number.
    assert!(!sure(Some(BAR), Some(Confidence { min_token_logprob: f32::NAN, ..GOOD }), &clean_hold(), "Volume thirty."));
}

#[test]
fn what_counts_as_a_number_in_a_transcript() {
    for t in ["Volume thirty.", "Volume 30", "volume thirteen", "Brightness eighty percent", "Volume one hundred", "Set the volume to fifty", "Volume sixteen.", "Volume zero."] {
        assert!(has_number(t), "{t}");
    }
    for t in ["Lock my computer.", "Open Notes.", "Turn the volume up.", "Mute the sound.", "What's on my calendar tomorrow?", "Add oat milk, to my party list."] {
        assert!(!has_number(t), "{t}");
    }
}

#[test]
fn whole_means_held_let_go_quiet_before_the_first_word_and_no_sound() {
    let l = clean_hold;
    assert!(l().whole());
    // 1. The start: the microphone opened after the press, so a word spoken at once is cut.
    for before in [Some(0), Some(100), Some(199), None] {
        assert!(!Listened { quiet_before_ms: before, ..l() }.whole(), "{before:?}: \"Don't lock my computer\" can be heard as \"Lock my computer\"");
    }
    assert!(Listened { quiet_before_ms: Some(200), ..l() }.whole(), "200 ms of quiet is enough");
    assert!(Listened { quiet_before_ms: Some(5000), ..l() }.whole());
    // 2. The key is held, not pressed once.
    assert!(!Listened { held_ms: None, ..l() }.whole(), "the shell did not see the key held");
    assert!(!Listened { held_ms: Some(699), ..l() }.whole(), "a short press is never sure");
    assert!(Listened { held_ms: Some(700), ..l() }.whole());
    for ended in [Ended::Quiet, Ended::Cap, Ended::Cancel, Ended::InputClosed] {
        assert!(!Listened { ended, ..l() }.whole(), "{ended:?}");
    }
    // Not sure either: the Lens's microphone button, any sound this machine played, and a sound that is unknown.
    assert!(!Listened { via: Via::MicButton, ..l() }.whole());
    assert!(!Listened { sound: Sound::Played, ..l() }.whole(), "a video, or our own \"Volume 30.\"");
    assert!(!Listened { sound: Sound::Unknown, ..l() }.whole(), "cannot tell is not silence");
}

#[test]
fn a_press_listens_while_held_and_stops_at_the_release() {
    // Held: a pause of 0.8 s inside the press, or any quiet, does not end the sentence.
    assert_eq!(step(Listen::Held, Key::Down, true), (Listen::Held, None), "\"Lock my computer ... at five\" is one sentence");
    assert_eq!(step(Listen::Held, Key::Down, false), (Listen::Held, None));
    assert_eq!(step(Listen::Held, Key::Up { held_ms: 1500 }, false), (Listen::Held, Some(Ended::Released)));
    assert_eq!(step(Listen::Held, Key::Up { held_ms: 1500 }, true), (Listen::Held, Some(Ended::Released)));
    assert_eq!(step(Listen::Held, Key::Up { held_ms: 700 }, false), (Listen::Held, Some(Ended::Released)));
    // A short press is what it is today: listen until speech ends, and that is never whole.
    assert_eq!(step(Listen::Held, Key::Up { held_ms: 699 }, false), (Listen::UntilQuiet, None));
    assert_eq!(step(Listen::Held, Key::Up { held_ms: 120 }, true), (Listen::UntilQuiet, Some(Ended::Quiet)));
    assert_eq!(step(Listen::UntilQuiet, Key::Up { held_ms: 120 }, false), (Listen::UntilQuiet, None));
    assert_eq!(step(Listen::UntilQuiet, Key::Down, true), (Listen::UntilQuiet, Some(Ended::Quiet)));
    // A shell that cannot see the key is a short press: until quiet, never whole.
    assert_eq!(step(Listen::UntilQuiet, Key::Unseen, false), (Listen::UntilQuiet, None));
    assert_eq!(step(Listen::UntilQuiet, Key::Unseen, true), (Listen::UntilQuiet, Some(Ended::Quiet)));
    assert_eq!(listen_for(Key::Unseen), Listen::UntilQuiet);
    assert_eq!(listen_for(Key::Down), Listen::Held);
    assert_eq!(listen_for(Key::Up { held_ms: 700 }), Listen::Held, "over already: step ends it at once");
    assert_eq!(listen_for(Key::Up { held_ms: 450 }), Listen::UntilQuiet, "press, then talk");
    for held_ms in [0, 150, 299] {
        let l = Listened { held_ms: Some(held_ms), ended: Ended::Quiet, ..clean_hold() };
        assert!(!l.whole());
    }
}

/// How much quiet came before the first speech, from the detector's own frames (100 ms each).
#[test]
fn quiet_before_the_first_word_is_counted_in_frames_of_the_detector() {
    assert_eq!(quiet_before(None), None, "no speech at all");
    assert_eq!(quiet_before(Some(0)), Some(0));
    assert_eq!(quiet_before(Some(1)), Some(100));
    assert_eq!(quiet_before(Some(2)), Some(200));
    assert_eq!(quiet_before(Some(7)), Some(700));
    assert_eq!(FRAME_MS, 100);
    assert_eq!(MIN_QUIET_BEFORE_MS, 200);
    assert_eq!(SHORT_PRESS_MS, 700);
}

// ---- the rows the collection script writes, and what the bar has to separate ----

fn row(kind: &str, transcript: &str, avg: f32, nsp: f32, min: f32, label: Label) -> Row {
    Row { id: "x".into(), kind: kind.into(), typed: "-".into(), transcript: transcript.into(), scores: Some(Confidence { avg_logprob: avg, no_speech_prob: nsp, min_token_logprob: min }), label, quiet_before_ms: Some(1000), speech_at_end: false }
}

#[test]
fn a_row_is_a_right_act_a_wrong_act_or_the_minds() {
    // `taken` is whether the lane reads the transcript as a command, `same` whether it is the plan of the typed form.
    assert_eq!(label(false, false), Label::Mind, "not read at all");
    assert_eq!(label(false, true), Label::Mind);
    assert_eq!(label(true, true), Label::Right);
    assert_eq!(label(true, false), Label::Wrong, "\"Unmute the sound\" heard as \"Mute the sound\"");
}

#[test]
fn a_row_of_the_table_is_read_and_a_row_of_nothing_heard_is_apart() {
    let r = parse_row("004-v1-clean\tact\tvolume 30\tVolume thirty.\t-0.31\t0.02\t-1.4\t1000\t0").unwrap();
    assert_eq!((r.id.as_str(), r.kind.as_str(), r.typed.as_str(), r.transcript.as_str()), ("004-v1-clean", "act", "volume 30", "Volume thirty."));
    assert_eq!(r.scores, Some(Confidence { avg_logprob: -0.31, no_speech_prob: 0.02, min_token_logprob: -1.4 }));
    let none = parse_row(&format!("005-v1-clean\tact\tvolume 30\t{NOTHING_HEARD}\t-\t-\t-\t-\t-")).unwrap();
    assert_eq!(none.scores, None, "nothing heard has no score; nan is not the best score");
    assert!(none.nothing_heard());
    assert!(parse_row("# a comment").is_none());
    assert!(parse_row("too\tfew").is_none());
    // A number that is not a number is not a score either.
    let nan = parse_row("006\tact\tvolume 30\tVolume thirty.\tnan\t0.1\t-1\t1000\t0").unwrap();
    assert_eq!(nan.scores, None);
}

/// Held, spoken into and let go while the speech model loaded: the microphone does not open afterwards.
#[test]
fn a_hold_let_go_before_the_microphone_was_open_does_not_listen() {
    assert!(let_go_before_open(Key::Up { held_ms: 700 }) && let_go_before_open(Key::Up { held_ms: 5000 }));
    for key in [Key::Down, Key::Unseen, Key::Up { held_ms: 699 }] {
        assert!(!let_go_before_open(key), "{key:?}");
    }
}

#[test]
fn the_report_gives_the_best_wrong_act_and_the_share_of_right_acts_above_it() {
    let rows = vec![
        row("act", "Volume thirty.", -0.2, 0.01, -0.9, Label::Right),
        row("act", "Volume thirty.", -0.4, 0.02, -1.1, Label::Right),
        row("act", "Lock my computer.", -0.1, 0.01, -0.3, Label::Right),
        row("act", "Mute the sound.", -0.35, 0.05, -0.8, Label::Wrong),
        Row { quiet_before_ms: Some(0), ..row("cut", "Mute the sound.", -0.05, 0.01, -0.2, Label::Wrong) },
        row("alone", "Thank you.", -0.9, 0.9, -3.0, Label::Mind),
        row("act", "Open Notes.", -0.3, 0.1, -0.7, Label::Mind),
        Row { id: "n".into(), kind: "act".into(), typed: "open notes".into(), transcript: NOTHING_HEARD.into(), scores: None, label: Label::Mind, quiet_before_ms: Some(1000), speech_at_end: false },
    ];
    let r = report(&rows);
    assert_eq!(r.rows, 8);
    assert_eq!(r.nothing_heard, 1, "counted apart");
    assert_eq!((r.right, r.wrong, r.mind), (3, 1, 2), "a row the detector refuses does not decide the bar");
    assert_eq!((r.cut_accepted, r.refused_wrong_acts.len()), (0, 1), "but it is listed");
    assert!(r.to_string().contains("else a wrong act") && r.to_string().contains("-0.050"), "{r}");
    // The same cut row with quiet the detector believed is a wrong act like any other.
    let cut = report(&[row("cut", "Mute the sound.", -0.05, 0.01, -0.2, Label::Wrong)]);
    assert_eq!((cut.wrong, cut.cut_accepted, cut.best_wrong_avg_logprob), (1, 1, Some(-0.05)));
    assert_eq!(r.best_wrong_avg_logprob, Some(-0.35), "the best score among the wrong acts");
    assert_eq!(r.best_wrong_min_token_logprob, Some(-0.8));
    assert_eq!(r.lowest_wrong_no_speech_prob, Some(0.05));
    // Above -0.35: -0.2 and -0.1, not -0.4.
    assert_eq!((r.right_above_avg, r.share_above_avg()), (2, Some(2.0 / 3.0)));
    // With a number: both the average and the lowest token must be above the best wrong act's: -0.2/-0.9 is not above -0.8.
    assert_eq!(r.right_with_number, 2);
    assert_eq!(r.right_with_number_above_both, 0);
    assert!(r.to_string().contains("nothing heard: 1"));
    assert!(r.to_string().contains("best wrong act"));
    // Every wrong act is listed with its transcript and scores.
    assert!(r.to_string().contains("Mute the sound.") && r.to_string().contains("-0.350") && r.to_string().contains("0.050"), "{r}");
    let none = report(&[row("act", "Open Notes.", -0.3, 0.1, -0.7, Label::Right)]);
    assert_eq!(none.best_wrong_avg_logprob, None, "no wrong act to separate from: no bar can be read from this");
    assert!(none.to_string().contains("no wrong act"));
}

#[test]
fn a_row_is_judged_with_the_bar_and_not_before_it() {
    let mine = |l| row("act", "Mute the sound.", -0.8, 0.3, -1.0, l);
    // A wrong act below the bar is the mind's; above it, it is taken, and that is a failure of the bar.
    assert_eq!(effective(Some(BAR), &mine(Label::Wrong)), Label::Mind);
    let above = row("act", "Mute the sound.", -0.1, 0.01, -0.3, Label::Wrong);
    assert_eq!(effective(Some(BAR), &above), Label::Wrong);
    assert_eq!(effective(Some(BAR), &row("act", "Mute the sound.", -0.1, 0.01, -0.3, Label::Right)), Label::Right);
    assert_eq!(effective(Some(BAR), &row("act", "Mute the sound.", -0.8, 0.3, -1.0, Label::Right)), Label::Mind, "a right act under the bar goes to the mind");
    assert_eq!(effective(None, &above), Label::Mind, "no bar: nothing is taken");
    // A number's lowest token.
    let number = row("act", "Volume thirty.", -0.1, 0.01, -2.5, Label::Wrong);
    assert_eq!(effective(Some(BAR), &number), Label::Mind);
    // Nothing heard has no score.
    let n = Row { scores: None, ..above.clone() };
    assert_eq!(effective(Some(BAR), &n), Label::Mind);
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
    let guide = Said::Setting("Choose Dark in Appearance.");
    assert_eq!(aloud(&guide, shared).as_deref(), Some("Choose Dark in Appearance."));
    assert_eq!(aloud(&guide, Screen { locked: true, shared_or_recorded: false }), None);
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

#[test]
fn a_sound_played_at_any_look_while_listening_is_a_sound_and_a_look_that_failed_is_not_silence() {
    // Each look is whether anything was playing: `Some(true)`, `Some(false)`, or `None` (could not ask).
    assert_eq!(sound_of([Some(false), Some(false), Some(false)]), Sound::Silent);
    assert_eq!(sound_of([Some(false), Some(true), Some(false)]), Sound::Played, "a video, or our own speech, for a moment");
    assert_eq!(sound_of([Some(true)]), Sound::Played);
    assert_eq!(sound_of([Some(false), None]), Sound::Unknown);
    assert_eq!(sound_of([None, Some(true)]), Sound::Played, "played wins over unknown");
    assert_eq!(sound_of(std::iter::empty()), Sound::Unknown, "no look at all");
}

/// Round 3: after the release the engine is given 400 ms more; speech still going at the end of that is not a
/// whole sentence.
#[test]
fn speech_still_going_after_the_tail_is_not_whole() {
    assert!(clean_hold().whole());
    assert!(!Listened { speech_at_end: true, ..clean_hold() }.whole());
    assert!(!sure(Some(BAR), Some(GOOD), &Listened { speech_at_end: true, ..clean_hold() }, "Lock my computer."));
    assert_eq!(TAIL_MS, 400);
    assert!(TAIL_MS >= (crate::capture::END_QUIET_FRAMES as u32 + 1) * FRAME_MS, "two whole quiet frames fit, wherever the word ends");
}

/// A hold without speech says so; it does not say "in 30 seconds".
#[test]
fn nothing_heard_in_a_hold_does_not_name_thirty_seconds() {
    assert_eq!(nothing_heard_said(Ended::Released), "I heard nothing.");
    assert!(nothing_heard_said(Ended::Cap).contains("30 seconds"));
    assert!(!nothing_heard_said(Ended::Quiet).contains("30 seconds"));
}

/// The recordings go through the shell's detector: what it makes of them is two more fields of the row, and a row
/// it would refuse (no quiet before the first word, speech still going at the end, no speech heard) is the mind's
/// whatever the words and scores are, so it shows in the table and does not decide the bar.
#[test]
fn what_the_shells_detector_does_with_a_recording_shows_in_its_row() {
    let r = parse_row("007-v1-clean\tact\tvolume 30\tVolume thirty.\t-0.31\t0.02\t-1.4\t300\t1").unwrap();
    assert_eq!((r.quiet_before_ms, r.speech_at_end), (Some(300), true));
    let none = parse_row("008\tact\tvolume 30\tVolume thirty.\t-0.31\t0.02\t-1.4\t-\t0").unwrap();
    assert_eq!(none.quiet_before_ms, None, "no speech heard by the detector");
    assert!(parse_row("009\tact\tvolume 30\tVolume thirty.\t-0.31\t0.02\t-1.4").is_none(), "seven fields: the detector's two are missing");
    let good = row("act", "Mute the sound.", -0.1, 0.01, -0.3, Label::Wrong);
    assert_eq!(effective(Some(BAR), &good), Label::Wrong);
    for refused in [Row { quiet_before_ms: Some(100), ..good.clone() }, Row { quiet_before_ms: None, ..good.clone() }, Row { speech_at_end: true, ..good.clone() }] {
        assert_eq!(effective(Some(BAR), &refused), Label::Mind, "{refused:?}");
        let rep = report(&[refused.clone(), row("act", "Open Notes.", -0.3, 0.1, -0.7, Label::Right)]);
        assert_eq!((rep.wrong, rep.shell_refused), (0, 1), "a row the shell refuses is not a wrong act");
    }
}
