use crate::*;

const SESSION_MS: Millis = 300_000;
const MAX_TURNS: u8 = 10;
const SETTLE_MS: Millis = 300;
const FIRST_FRAME_MS: Millis = 500;
const LISTEN_MS: Millis = 8_000;
const SPEECH_MS: Millis = 30_000;
const MIN_CLEAR_MS: Millis = 300;

#[derive(Default)]
pub struct State {
    generation: Session,
    last_at: Millis,
    chain: Option<Chain>,
}

struct Chain {
    session: Session,
    scope: Scope,
    mode: Mode,
    expires: Millis,
    turns: u8,
    phase: Phase,
}

#[derive(Clone, Copy)]
enum Phase {
    Waiting(Option<Device>),
    Answering {
        turn: Turn,
        ended: bool,
        drained: bool,
    },
    Settling {
        turn: Turn,
        until: Millis,
    },
    Tone(Turn),
    Opening {
        device: Device,
        before: Millis,
        opened: bool,
        retry_until: Option<Millis>,
    },
    Listening(Capture),
    Hearing {
        capture: Capture,
        until: Millis,
    },
    Decoding(Capture),
}

#[derive(Clone, Copy)]
struct Capture {
    device: Device,
    samples: u64,
    listen_until: Millis,
}

impl Phase {
    fn sign(self) -> Sign {
        match self {
            Self::Waiting(_) => Sign::Waiting,
            Self::Answering { .. } => Sign::Answering,
            Self::Settling { .. } => Sign::Settling,
            Self::Tone(_) => Sign::Tone,
            Self::Opening { .. } => Sign::Opening,
            Self::Listening(c) => Sign::Listening {
                until: c.listen_until,
            },
            Self::Hearing { .. } => Sign::Hearing,
            Self::Decoding(_) => Sign::Decoding,
        }
    }

    fn stream(self) -> Option<Device> {
        match self {
            Self::Opening { device, .. } => Some(device),
            Self::Listening(c) | Self::Hearing { capture: c, .. } | Self::Decoding(c) => {
                Some(c.device)
            }
            _ => None,
        }
    }

    fn alarm(self, expires: Millis) -> Millis {
        expires.min(match self {
            Self::Settling { until, .. } | Self::Hearing { until, .. } => until,
            Self::Opening { before, .. } => before,
            Self::Listening(c) => c.listen_until,
            _ => expires,
        })
    }
}

impl State {
    pub fn sign(&self) -> Option<Sign> {
        self.chain.as_ref().map(|c| c.phase.sign())
    }

    /// Session and deadline of the one live alarm.
    pub fn alarm(&self) -> Option<(Session, Millis)> {
        self.chain
            .as_ref()
            .map(|c| (c.session, c.phase.alarm(c.expires)))
    }

    /// Accepted prefix of the current recording. The shell owns the
    /// samples and may retain exactly this half-open range until Wipe.
    pub fn captured(&self) -> Option<(Device, std::ops::Range<u64>)> {
        match self.chain.as_ref()?.phase {
            Phase::Listening(c) | Phase::Hearing { capture: c, .. } | Phase::Decoding(c) => {
                Some((c.device, 0..c.samples))
            }
            _ => None,
        }
    }

    fn live(&self, session: Session, now: Millis, gates: Gates) -> Option<Phase> {
        let c = self.chain.as_ref()?;
        (self.last_at <= now
            && c.session == session
            && now < c.expires
            && gates.mode == c.mode
            && gates.allow(c.scope))
        .then_some(c.phase)
    }

    /// Recheck at the worker boundary, against current state, before opening.
    /// A revoked permit never authorizes another stream.
    pub fn permits_open(&self, permit: &Permit, now: Millis, gates: Gates) -> bool {
        matches!(self.live(permit.device.session, now, gates),
            Some(Phase::Opening { device, before, opened: false, .. })
                if device == permit.device && before == permit.before && now < before)
    }

    /// Check immediately before dispatch, including when a card appeared
    /// between decoding and handing the command to the mind.
    pub fn permits_delivery(&self, from: Device, now: Millis, gates: Gates) -> bool {
        matches!(self.live(from.session, now, gates), Some(Phase::Waiting(Some(d))) if d == from)
    }

    fn stop(&mut self, out: &mut Vec<Command<'_>>, automatic: bool) {
        let Some(c) = self.chain.take() else { return };
        if let Some(d) = c.phase.stream() {
            if !matches!(c.phase, Phase::Decoding(_)) {
                out.push(Command::Close(d, Finish::Discard));
            }
            out.push(Command::Wipe(d));
        }
        if automatic {
            out.push(Command::ToneDown);
        }
        out.push(Command::Hide);
    }
}

/// Deliver callbacks with their original ids and a fresh time and gate
/// snapshot. The clock counts sleep. Only a new local generation can arm
/// the chain, including after a press with the preference off.
pub fn reduce<'a>(mut state: State, event: Event<'a>) -> (State, Vec<Command<'a>>) {
    let mut out = Vec::new();
    let Event {
        at,
        session,
        gates,
        input,
    } = event;
    let previous = state.sign();
    let alarm = state.alarm();
    let live_stream = state.chain.as_ref().and_then(|c| c.phase.stream());
    // A blocking open may finish after cancellation or even in a new
    // session. The close targets this result only, never a global device.
    if let Input::Opened(d) = &input {
        if d.session == session && Some(*d) != live_stream {
            out.push(Command::Close(*d, Finish::Discard));
            out.push(Command::Wipe(*d));
        }
    }

    let fresh = matches!(input, Input::Press(Source::VoiceKey | Source::ChatMic))
        && session > state.generation;
    if fresh {
        state.stop(&mut out, false);
        state.generation = session;
        if at >= state.last_at && gates.allow(gates.scope) {
            state.chain = at.checked_add(SESSION_MS).map(|expires| Chain {
                session,
                scope: gates.scope,
                mode: gates.mode,
                expires,
                turns: 0,
                phase: Phase::Waiting(None),
            });
        }
    } else if let Some(c) = &mut state.chain {
        if c.session != session {
            return (state, out);
        }
        if at < state.last_at
            || at >= c.expires
            || !gates.allow(c.scope)
            || gates.mode != c.mode
            || matches!(input, Input::End(_))
            || matches!(input, Input::Lost(d) if Some(d) == live_stream)
        {
            state.stop(&mut out, false);
        } else {
            match c.step(at, input, &mut out) {
                Next::Stay => {}
                Next::Move(phase) => c.phase = phase,
                Next::Stop => state.stop(&mut out, false),
                Next::Quiet => state.stop(&mut out, true),
            }
        }
    } else {
        return (state, out);
    }
    state.last_at = state.last_at.max(at);
    if let Some(c) = &state.chain {
        let sign = c.phase.sign();
        if fresh || previous != Some(sign) {
            out.push(Command::Show(sign));
            match c.phase {
                Phase::Tone(turn) => out.push(Command::ToneUp(turn)),
                Phase::Opening { device, before, .. } => {
                    out.push(Command::Open(Permit { device, before }))
                }
                _ => {}
            }
        }
        if let Some(next) = state.alarm().filter(|next| Some(*next) != alarm) {
            out.push(Command::Arm(next.1));
        }
    }
    (state, out)
}

enum Next {
    Stay,
    Move(Phase),
    Stop,
    Quiet,
}

impl Chain {
    fn deadline(&self, at: Millis, duration: Millis) -> Millis {
        at.saturating_add(duration).min(self.expires)
    }

    fn opening(&self, at: Millis, turn: Turn, retry_until: Option<Millis>) -> Next {
        // 500 ms inclusive on a millisecond clock. Everything else uses
        // exclusive endpoints, so sample and timer ordering cannot race.
        let before = self
            .deadline(at, FIRST_FRAME_MS + 1)
            .min(retry_until.unwrap_or(self.expires));
        let device = Device {
            session: self.session,
            turn,
            attempt: u8::from(retry_until.is_some()),
        };
        Next::Move(Phase::Opening {
            device,
            before,
            opened: false,
            retry_until,
        })
    }

    fn hear(&self, at: Millis, capture: Capture) -> Next {
        Next::Move(Phase::Hearing {
            capture,
            until: self.deadline(at, SPEECH_MS),
        })
    }

    fn decode(c: Capture, out: &mut Vec<Command<'_>>) -> Next {
        out.push(Command::Close(
            c.device,
            Finish::Decode { samples: c.samples },
        ));
        Next::Move(Phase::Decoding(c))
    }

    fn step<'a>(&mut self, at: Millis, input: Input<'a>, out: &mut Vec<Command<'a>>) -> Next {
        use Next::*;
        use Phase::*;

        // Deadlines apply even if a worker beats the timer into the event
        // queue. A late frame is never part of the accepted sample span.
        match self.phase {
            Opening { before, .. } if at >= before => return Quiet,
            Listening(c) if at >= c.listen_until => return Quiet,
            Hearing { capture, until } if at >= until => return Self::decode(capture, out),
            _ => {}
        }

        match (self.phase, input) {
            (Waiting(expected), Input::Accepted { turn, after, ears }) if after == expected => {
                if after.is_some_and(|d| d.turn.sequence >= turn.sequence) {
                    return Stay;
                }
                self.turns += 1;
                if ears != Ears::Parakeet || self.turns >= MAX_TURNS {
                    return Stop;
                }
                Move(Answering {
                    turn,
                    ended: false,
                    drained: false,
                })
            }
            (
                Answering {
                    turn,
                    ended,
                    drained,
                },
                event,
            ) => {
                let (ended, drained) = match event {
                    Input::AnswerEnded(t, result) if t == turn && !ended => {
                        if result != Answer::Complete {
                            return Stop;
                        }
                        (true, drained)
                    }
                    Input::PlaybackEnded(t, result) if t == turn && !drained => {
                        if result != Playback::Drained {
                            return Stop;
                        }
                        (ended, true)
                    }
                    _ => return Stay,
                };
                if ended && drained {
                    Move(Settling {
                        turn,
                        until: self.deadline(at, SETTLE_MS),
                    })
                } else {
                    Move(Answering {
                        turn,
                        ended,
                        drained,
                    })
                }
            }
            (Settling { turn, until }, Input::Timer(due)) if due == until && at >= until => {
                Move(Tone(turn))
            }
            (Tone(turn), Input::ToneEnded(t, playback)) if turn == t => {
                if playback != Playback::Drained {
                    return Stop;
                }
                self.opening(at, turn, None)
            }
            (
                Opening {
                    device,
                    before,
                    retry_until,
                    ..
                },
                Input::Opened(d),
            ) if d == device => Move(Opening {
                device,
                before,
                opened: true,
                retry_until,
            }),
            (
                Opening {
                    device,
                    opened: true,
                    retry_until,
                    ..
                },
                Input::Frame {
                    device: d,
                    samples,
                    speech,
                },
            ) if d == device && samples > 0 => {
                let listen_until = retry_until.unwrap_or_else(|| self.deadline(at, LISTEN_MS));
                let c = Capture {
                    device,
                    samples,
                    listen_until,
                };
                if speech {
                    self.hear(at, c)
                } else {
                    Move(Listening(c))
                }
            }
            (Listening(c), Input::SpeechBegan(d)) if d == c.device => self.hear(at, c),
            (
                Listening(mut c),
                Input::Frame {
                    device,
                    samples,
                    speech,
                },
            ) if device == c.device && samples > c.samples => {
                c.samples = samples;
                if speech {
                    self.hear(at, c)
                } else {
                    Move(Listening(c))
                }
            }
            (
                Hearing { mut capture, until },
                Input::Frame {
                    device, samples, ..
                },
            ) if device == capture.device && samples > capture.samples => {
                capture.samples = samples;
                Move(Hearing { capture, until })
            }
            (Hearing { capture, .. }, Input::SpeechEnded(d)) if d == capture.device => {
                Self::decode(capture, out)
            }
            (Decoding(c), Input::PersonClosed(d)) if d == c.device => Stop,
            (
                Decoding(c),
                Input::Words {
                    device,
                    ears,
                    clear_ms,
                    text,
                },
            ) if device == c.device => {
                if ears != Ears::Parakeet {
                    return Stop;
                }
                if clear_ms < MIN_CLEAR_MS || text.trim().is_empty() {
                    if device.attempt != 0 || at >= c.listen_until {
                        return Quiet;
                    }
                    out.push(Command::Wipe(device));
                    return self.opening(at, device.turn, Some(c.listen_until));
                }
                out.push(Command::Wipe(device));
                out.push(Command::GiveWords {
                    from: device,
                    text,
                    origin: Origin::Heard,
                });
                Move(Waiting(Some(device)))
            }
            _ => Stay,
        }
    }
}
