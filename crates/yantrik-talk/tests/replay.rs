mod support;

use std::collections::VecDeque;
use support::{safe, Desk};
use yantrik_talk::*;

fn turn(t: Turn) -> String {
    format!("{}:{}", t.sequence, t.playback)
}

fn stream(d: Device) -> String {
    format!("{}:{}", turn(d.turn), d.attempt)
}

fn sign(s: Sign) -> String {
    match s {
        Sign::Listening { until } => format!("listening {until}"),
        _ => format!("{s:?}").to_lowercase(),
    }
}

fn command(c: Command<'_>) -> String {
    match c {
        Command::Show(s) => format!("show {}", sign(s)),
        Command::Hide => "hide".into(),
        Command::Arm(at) => format!("arm {at}"),
        Command::ToneUp(t) => format!("tone-up {}", turn(t)),
        Command::ToneDown => "tone-down".into(),
        Command::Open(p) => format!("open {} {}", stream(p.device), p.before),
        Command::Close(d, Finish::Discard) => format!("close {} discard", stream(d)),
        Command::Close(d, Finish::Decode { samples }) => {
            format!("close {} decode {samples}", stream(d))
        }
        Command::Wipe(d) => format!("wipe {}", stream(d)),
        Command::GiveWords {
            origin: Origin::Pressed,
            ..
        } => panic!("a continuation was promoted to a press"),
        Command::GiveWords {
            from,
            text,
            origin: Origin::Heard,
        } => format!("give {} {text}", stream(from)),
    }
}

fn parse(line: &str) -> Event<'_> {
    let mut parts = line.split_whitespace().collect::<Vec<_>>();
    let at = parts[0].parse().unwrap();
    let session = parts[1].parse().unwrap();
    let mut gates = safe();
    if let Some(reason) = parts.last().unwrap().strip_prefix('!') {
        match reason {
            "disabled" => gates.enabled = false,
            "bypass" => gates.mode = Mode::Bypass,
            "unknown" => gates.mode = Mode::Unknown,
            "mute" => gates.input_unmuted = false,
            "card" => gates.no_card_or_prompt = false,
            "focus" => gates.chat_in_front = false,
            "route" => gates.scope.route += 1,
            "ears" => gates.parakeet_ready = false,
            _ => panic!("unknown gate {reason}"),
        }
        parts.pop();
    }
    let turn = || Turn {
        sequence: parts[3].parse().unwrap(),
        playback: parts[4].parse().unwrap(),
    };
    let device = || Device {
        session,
        turn: turn(),
        attempt: parts[5].parse().unwrap(),
    };
    let ears = |s: &str| {
        if s == "fallback" {
            Ears::Fallback
        } else {
            Ears::Parakeet
        }
    };
    let playback = || match parts.get(5).copied() {
        None => Playback::Drained,
        Some("muted") => Playback::Muted,
        Some("empty") => Playback::Empty,
        Some("failed") => Playback::Failed,
        _ => panic!("{line}"),
    };
    let input = match parts[2] {
        "press" => Input::Press(match parts[3] {
            "key" => Source::VoiceKey,
            "mic" => Source::ChatMic,
            "synthetic" => Source::Other,
            _ => panic!("{line}"),
        }),
        "accepted" => Input::Accepted {
            turn: turn(),
            after: None,
            ears: ears(parts.get(5).copied().unwrap_or("parakeet")),
        },
        "continued" => Input::Accepted {
            turn: Turn {
                sequence: parts[6].parse().unwrap(),
                playback: parts[7].parse().unwrap(),
            },
            after: Some(device()),
            ears: Ears::Parakeet,
        },
        "ended" => Input::AnswerEnded(
            turn(),
            if parts.len() == 5 {
                Answer::Complete
            } else {
                Answer::Cancelled
            },
        ),
        "drained" => Input::PlaybackEnded(turn(), playback()),
        "tone" => Input::ToneEnded(turn(), playback()),
        "opened" => Input::Opened(device()),
        "lost" => Input::Lost(device()),
        "frame" => Input::Frame {
            device: device(),
            samples: parts[6].parse().unwrap(),
            speech: parts.get(7) == Some(&"speech"),
        },
        "begin" => Input::SpeechBegan(device()),
        "finish" => Input::SpeechEnded(device()),
        "words" => Input::Words {
            device: device(),
            ears: ears(parts[6]),
            clear_ms: parts[7].parse().unwrap(),
            text: parts.get(8).copied().unwrap_or(""),
        },
        "dismiss" => Input::PersonClosed(device()),
        "timer" => Input::Timer(parts[3].parse().unwrap()),
        "check" => Input::Check,
        "end" => Input::End(match parts[3] {
            "esc" => Reason::Escape,
            "lock" => Reason::LockRequested,
            "sleep" => Reason::Sleep,
            "card" => Reason::Card,
            "mind" => Reason::OtherMind,
            "new" => Reason::NewChat,
            "route" => Reason::RouteChanged,
            "stop" => Reason::Stop,
            "queue" => Reason::Queue,
            "window" => Reason::OtherWindow,
            _ => panic!("{line}"),
        }),
        _ => panic!("{line}"),
    };
    Event {
        at,
        session,
        gates,
        input,
    }
}

fn totals(d: &Desk) -> String {
    let spans = d
        .spans
        .iter()
        .map(|(_, r)| format!("{}..{}", r.start, r.end))
        .collect::<Vec<_>>();
    format!(
        "{}/{} {} {} {} {}",
        d.opens,
        d.opened,
        d.sent.len(),
        d.wipes,
        if spans.is_empty() {
            "-".into()
        } else {
            spans.join(",")
        },
        d.sign.map(sign).unwrap_or_else(|| "off".into())
    )
}

fn replay(script: &str) {
    let mut desk = Desk::default();
    let mut commands = VecDeque::new();
    let mut done = false;
    for (index, line) in script.lines().enumerate() {
        let n = index + 1;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(expected) = line.strip_prefix("> ") {
            assert_eq!(commands.pop_front().as_deref(), Some(expected), "line {n}");
            continue;
        }
        assert!(
            commands.is_empty(),
            "unexpected output before line {n}: {commands:?}"
        );
        if let Some(expected) = line.strip_prefix("= ") {
            assert_eq!(totals(&desk), expected, "line {n}");
            desk = Desk::default();
            done = true;
        } else {
            let e = parse(line);
            commands.extend(
                desk.step(e.at, e.session, e.gates, e.input)
                    .into_iter()
                    .map(command),
            );
            done = false;
        }
    }
    assert!(done && commands.is_empty(), "missing totals");
}

macro_rules! cases {
    ($($name:ident),*) => {$(
        #[test]
        fn $name() {
            replay(include_str!(concat!("replays/", stringify!($name), ".txt")));
        }
    )*}
}

cases!(
    disabled,
    silence,
    dismiss,
    late_callbacks,
    interlocks,
    watchdogs,
    reordered,
    noise,
    fallback,
    five_questions,
    radio
);
