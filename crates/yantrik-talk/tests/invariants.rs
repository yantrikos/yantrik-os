mod support;

use support::{safe, Desk};
use yantrik_talk::*;

fn stream(session: Session, sequence: u64) -> Device {
    Device {
        session,
        turn: Turn {
            sequence,
            playback: 50 + sequence,
        },
        attempt: 0,
    }
}

fn path(d: Device) -> Vec<(Millis, Input<'static>)> {
    let turn = d.turn;
    vec![
        (0, Input::Press(Source::VoiceKey)),
        (
            1,
            Input::Accepted {
                turn,
                after: None,
                ears: Ears::Parakeet,
            },
        ),
        (10, Input::AnswerEnded(turn, Answer::Complete)),
        (20, Input::PlaybackEnded(turn, Playback::Drained)),
        (320, Input::Timer(320)),
        (400, Input::ToneEnded(turn, Playback::Drained)),
        (410, Input::Opened(d)),
        (
            420,
            Input::Frame {
                device: d,
                samples: 160,
                speech: false,
            },
        ),
        (430, Input::SpeechBegan(d)),
        (800, Input::SpeechEnded(d)),
        (
            900,
            Input::Words {
                device: d,
                ears: Ears::Parakeet,
                clear_ms: 300,
                text: "/allow",
            },
        ),
    ]
}

fn prefix(n: usize) -> Desk {
    let mut desk = Desk::default();
    for (at, input) in path(stream(1, 1)).into_iter().take(n) {
        desk.step(at, 1, safe(), input);
    }
    desk
}

fn blocked() -> Vec<Gates> {
    let mut bad = Vec::new();
    macro_rules! deny {
        ($($field:ident),*) => {$(bad.push(Gates { $field: false, ..safe() });)*}
    }
    deny!(
        enabled,
        chat_in_front,
        unlocked_and_no_lock_pending,
        input_unmuted,
        output_audible,
        parakeet_ready,
        recently_active,
        no_card_or_prompt,
        queue_empty,
        no_control_request
    );
    for mode in [Mode::Unknown, Mode::Bypass, Mode::Private] {
        bad.push(Gates { mode, ..safe() });
    }
    let s = safe().scope;
    for scope in [
        Scope { seat: 9, ..s },
        Scope { user: 9, ..s },
        Scope { chat: 9, ..s },
        Scope { mind: 9, ..s },
        Scope { route: 9, ..s },
    ] {
        bad.push(Gates { scope, ..safe() });
    }
    bad
}

#[test]
fn recheck_every_gate_on_each_transition_including_delivery() {
    for n in 1..path(stream(1, 1)).len() {
        for gates in blocked() {
            let mut desk = prefix(n);
            for (index, (at, input)) in path(stream(1, 1)).into_iter().enumerate().skip(n) {
                let out = desk.step(at, 1, if index == n { gates } else { safe() }, input);
                assert!(!out.iter().any(|c| matches!(
                    c,
                    Command::ToneUp(_) | Command::Open(_) | Command::GiveWords { .. }
                )));
                assert!(desk.sign.is_none());
            }
        }
    }
}

#[test]
fn every_end_is_terminal_in_every_phase_even_after_unlock() {
    use Reason::*;
    for reason in [
        Card,
        Queue,
        Control,
        Typing,
        OtherWindow,
        LockRequested,
        Locked,
        Muted,
        Private,
        Escape,
        Stop,
        Disabled,
        NewChat,
        OtherMind,
        ChatClosed,
        Sleep,
        RouteChanged,
        OtherUser,
        Bypass,
        RecogniserLost,
        ModeChanged,
        Unknown,
    ] {
        for n in 1..=11 {
            let mut desk = prefix(n);
            let now = path(stream(1, 1))[n - 1].0;
            desk.step(now, 1, safe(), Input::End(reason));
            for (_, input) in path(stream(1, 1)) {
                desk.step(now + 1, 1, safe(), input);
                assert!(desk.sign.is_none() && desk.device.is_none());
            }
        }
    }
}

#[test]
fn stale_permit_cannot_open_or_close_a_new_stream() {
    let old = stream(1, 1);
    let mut desk = prefix(5);
    let permit = desk
        .step(
            400,
            1,
            safe(),
            Input::ToneEnded(old.turn, Playback::Drained),
        )
        .into_iter()
        .find_map(|c| {
            if let Command::Open(p) = c {
                Some(p)
            } else {
                None
            }
        })
        .unwrap();
    for g in blocked() {
        assert!(!desk.state.permits_open(&permit, 401, g));
    }
    assert!(!desk.state.permits_open(&permit, 901, safe()));
    desk.step(401, 1, safe(), Input::End(Reason::Stop));
    assert!(!desk.state.permits_open(&permit, 401, safe()));
    let new = stream(2, 1);
    for (at, input) in path(new).into_iter().take(8) {
        let shifted = match input {
            Input::Timer(due) => Input::Timer(due + 500),
            other => other,
        };
        desk.step(at + 500, 2, safe(), shifted);
    }
    let commands = desk.step(930, 1, safe(), Input::Opened(old));
    assert!(commands == [Command::Close(old, Finish::Discard), Command::Wipe(old)]);
    desk.step(931, 1, safe(), Input::Lost(old));
    desk.step(932, 1, safe(), Input::Timer(901));
    assert_eq!(desk.device, Some(new));
    assert_eq!(desk.state.captured(), Some((new, 0..160)));
    desk.step(933, 2, safe(), Input::Lost(new));
    assert!(desk.device.is_none() && desk.sign.is_none());
}

#[test]
fn slash_text_is_only_an_ordinary_turn_and_cannot_be_dispatched_after_a_card() {
    let mut desk = prefix(10);
    let (at, words) = path(stream(1, 1)).pop().unwrap();
    let out = desk.step(at, 1, safe(), words);
    assert!(matches!(out[1], Command::GiveWords { text: "/allow", .. }));
    for g in blocked() {
        assert!(!desk.state.permits_delivery(stream(1, 1), 901, g));
    }
    desk.step(901, 1, safe(), Input::End(Reason::Card));
    assert!(!desk.state.permits_delivery(stream(1, 1), 902, safe()));
}

#[test]
fn only_normal_nonempty_audio_and_complete_answers_can_continue() {
    let d = stream(1, 1);
    for result in [
        Playback::Cancelled,
        Playback::Skipped,
        Playback::Muted,
        Playback::PlayerExited,
        Playback::Empty,
        Playback::Failed,
    ] {
        let mut before = prefix(3);
        before.step(20, 1, safe(), Input::PlaybackEnded(d.turn, result));
        assert!(before.sign.is_none());
        let mut after = prefix(5);
        after.step(400, 1, safe(), Input::ToneEnded(d.turn, result));
        assert!(after.sign.is_none() && after.opens == 0);
    }
    for result in [Answer::Cancelled, Answer::Failed, Answer::Silent] {
        let mut desk = prefix(2);
        desk.step(20, 1, safe(), Input::AnswerEnded(d.turn, result));
        assert!(desk.sign.is_none());
    }
}

#[test]
fn hard_session_expiry_beats_audio_and_cannot_wrap() {
    let mut desk = prefix(3);
    let d = stream(1, 1);
    desk.step(
        299_000,
        1,
        safe(),
        Input::PlaybackEnded(d.turn, Playback::Drained),
    );
    desk.step(299_300, 1, safe(), Input::Timer(299_300));
    desk.step(
        299_400,
        1,
        safe(),
        Input::ToneEnded(d.turn, Playback::Drained),
    );
    desk.step(299_450, 1, safe(), Input::Opened(d));
    desk.step(
        299_500,
        1,
        safe(),
        Input::Frame {
            device: d,
            samples: 1,
            speech: true,
        },
    );
    assert_eq!(desk.state.alarm(), Some((1, 300_000)));
    desk.step(300_000, 1, safe(), Input::SpeechEnded(d));
    assert!(desk.sent.is_empty() && desk.device.is_none() && desk.sign.is_none());
    desk.step(u64::MAX - 1, 2, safe(), Input::Press(Source::ChatMic));
    assert!(desk.sign.is_none());
}

// A reproducible shuffle and a virtual boot clock, independent of wall time.
struct Rng(u64);
impl Rng {
    fn pick(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % limit
    }
}

fn fire_through(desk: &mut Desk, at: Millis) {
    while let Some((session, due)) = desk.state.alarm().filter(|&(_, due)| due <= at) {
        desk.step(due, session, safe(), Input::Timer(due));
        assert_ne!(desk.state.alarm(), Some((session, due)));
    }
}

#[test]
fn shuffled_minutes_keep_the_device_and_turn_invariants() {
    let mut opens = 0;
    let mut deliveries = 0;
    let batch = std::env::var("TALK_REPLAY_BATCH")
        .map(|s| s.parse::<u32>().unwrap())
        .unwrap_or(0);
    for seed in 1..=128 {
        let mut rng = Rng((u64::from(batch) << 32) | seed);
        let mut desk = Desk::default();
        for session in 1..=60 {
            let base = (session - 1) * 1000;
            let d = stream(session, 1);
            let mut events = path(d);
            // Keep a varying prefix, then reorder the rest and inject
            // duplicates, late callbacks and interruptions at arbitrary times.
            let keep = rng.pick(events.len() + 1);
            let mut suffix = events.split_off(keep);
            suffix.push((0, Input::Opened(d)));
            suffix.push((0, Input::PlaybackEnded(d.turn, Playback::Drained)));
            suffix.push((
                0,
                Input::Words {
                    device: d,
                    ears: Ears::Parakeet,
                    clear_ms: 500,
                    text: "again",
                },
            ));
            suffix.push((0, Input::End(Reason::Escape)));
            suffix.push((0, Input::Lost(d)));
            for i in (1..suffix.len()).rev() {
                suffix.swap(i, rng.pick(i + 1));
            }
            let end_of_prefix = events.last().map_or(0, |e| e.0);
            for (i, (_, input)) in suffix.into_iter().enumerate() {
                events.push((end_of_prefix + 1 + i as u64, input));
            }
            let mut ended = false;
            for (offset, input) in events {
                let now = base + offset;
                fire_through(&mut desk, now);
                let input = match input {
                    Input::Timer(due) => Input::Timer(base + due),
                    other => other,
                };
                let stopping = matches!(input, Input::End(_));
                let press = matches!(input, Input::Press(_));
                if rng.pick(5) == 0 && session > 1 {
                    desk.step(
                        now,
                        session - 1,
                        safe(),
                        Input::Opened(stream(session - 1, 1)),
                    );
                }
                let gates = if rng.pick(31) == 0 {
                    Gates {
                        queue_empty: false,
                        ..safe()
                    }
                } else {
                    safe()
                };
                desk.step(now, session, gates, input);
                if press {
                    ended = false;
                }
                if stopping {
                    ended = true;
                }
                if ended {
                    assert!(desk.device.is_none());
                }
            }
        }
        fire_through(&mut desk, 60_000);
        long_conversation(&mut rng);
        opens += desk.opens;
        deliveries += desk.sent.len();
    }
    assert!(
        opens > 1000 && deliveries > 100,
        "check non-vacuous coverage"
    );
}

// One deliberate press, followed by unsolicited attempts for ten virtual
// minutes. Vary answer length, drain order and stalls at each audio boundary.
fn long_conversation(rng: &mut Rng) {
    let mut desk = Desk::default();
    let mut now = 0;
    let mut after = None;
    let mut turns = 0;
    let mut expired = 0;
    let slow = rng.pick(2) == 0;
    desk.step(0, 1, safe(), Input::Press(Source::ChatMic));
    for sequence in 1..=14 {
        let d = stream(1, sequence);
        let mut feed = |delay, input| {
            now += delay;
            fire_through(&mut desk, now);
            let eligible = desk.sign == Some(Sign::Waiting);
            if eligible && matches!(input, Input::Accepted { .. }) {
                turns += 1;
            }
            desk.step(now, 1, safe(), input);
            if now >= 300_000 || turns >= 10 {
                expired += 1;
                assert!(desk.device.is_none() && desk.sign.is_none());
            }
        };
        feed(
            10,
            Input::Accepted {
                turn: d.turn,
                after,
                ears: Ears::Parakeet,
            },
        );
        let mut ends = [
            Input::PlaybackEnded(d.turn, Playback::Drained),
            Input::AnswerEnded(d.turn, Answer::Complete),
        ];
        if rng.pick(2) == 0 {
            ends.reverse();
        }
        for event in ends {
            feed(1 + rng.pick(if slow { 40_000 } else { 300 }) as u64, event);
        }
        feed(400, Input::ToneEnded(d.turn, Playback::Drained));
        feed(10, Input::Opened(d));
        let delay = if rng.pick(40) == 0 { 501 } else { 100 };
        feed(
            delay,
            Input::Frame {
                device: d,
                samples: 160,
                speech: false,
            },
        );
        let delay = if rng.pick(32) == 0 {
            8600
        } else {
            rng.pick(8000) as u64
        };
        feed(delay, Input::SpeechBegan(d));
        feed(500, Input::SpeechEnded(d));
        feed(
            50,
            Input::Words {
                device: d,
                ears: Ears::Parakeet,
                clear_ms: 400,
                text: "radio",
            },
        );
        after = Some(d);
    }
    let stop = now.max(600_000);
    fire_through(&mut desk, stop);
    desk.step(stop, 1, safe(), Input::Check);
    assert!(expired > 0 || desk.sent.len() < 9);
    assert!(desk.device.is_none() && desk.sign.is_none() && desk.sent.len() <= 9);
}

#[test]
fn bypass_heard_requests_and_helpers_need_a_press_for_every_change() {
    use Effect::*;
    assert_eq!(Origin::default(), Origin::Heard);
    let mut desk = Desk::default();
    let gates = Gates {
        mode: Mode::Bypass,
        ..safe()
    };
    let mut delivered = 0;
    for (at, input) in path(stream(1, 1)) {
        for command in desk.step(at, 1, gates, input) {
            if let Command::GiveWords { origin, .. } = command {
                delivered += 1;
                assert_eq!(origin, Origin::Heard);
                for effect in [Send, Delete, Change, Unknown] {
                    assert!(origin.requires_press(effect));
                    assert!(origin
                        .inherit(Origin::Pressed)
                        .inherit(Origin::Pressed)
                        .requires_press(effect));
                    assert!(!Origin::Pressed.requires_press(effect));
                }
                for effect in [Read, Show, Answer] {
                    assert!(!origin.requires_press(effect));
                }
            }
        }
    }
    assert_eq!(delivered, 1);
    assert_eq!(Origin::Pressed.inherit(Origin::default()), Origin::Heard);
}

#[test]
fn an_origin_only_ever_gets_stricter() {
    use Origin::*;
    let ladder = [Pressed, Program, Heard, Phone];
    for (i, a) in ladder.into_iter().enumerate() {
        assert_eq!(Origin::parse(a.as_str()), Some(a));
        for (j, b) in ladder.into_iter().enumerate() {
            assert_eq!(a.inherit(b), ladder[i.max(j)]);
        }
        assert_eq!(a.requires_press(Effect::Send), i >= 2, "{a:?}");
        assert!(!a.requires_press(Effect::Read));
    }
    assert_eq!(Origin::parse("voice"), None);
}

#[test]
fn bypass_never_opens_while_locked() {
    let mut desk = Desk::default();
    let locked = Gates {
        mode: Mode::Bypass,
        unlocked_and_no_lock_pending: false,
        ..safe()
    };
    for (at, input) in path(stream(1, 1)) {
        // Late device callbacks still require cleanup, even on a locked screen.
        for command in desk.step(at, 1, locked, input) {
            assert!(matches!(
                command,
                Command::Close(..) | Command::Wipe(_) | Command::Hide
            ));
        }
    }
    assert!(desk.sign.is_none() && desk.device.is_none());
}
