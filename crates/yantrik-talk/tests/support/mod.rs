use yantrik_talk::*;

pub fn safe() -> Gates {
    Gates {
        scope: Scope {
            seat: 1,
            user: 2,
            chat: 3,
            mind: 4,
            route: 5,
        },
        mode: Mode::Normal,
        enabled: true,
        chat_in_front: true,
        unlocked_and_no_lock_pending: true,
        input_unmuted: true,
        output_audible: true,
        parakeet_ready: true,
        recently_active: true,
        no_card_or_prompt: true,
        queue_empty: true,
        no_control_request: true,
    }
}

/// A fake executor. Observe commands in order, independently of the final
/// state. Count pending permits as open for the one-stream invariant.
#[derive(Default)]
pub struct Desk {
    pub state: State,
    pub opens: usize,
    pub opened: usize,
    pub wipes: usize,
    pub sent: Vec<(u64, u64)>,
    pub spans: Vec<(Device, std::ops::Range<u64>)>,
    pub device: Option<Device>,
    pub sign: Option<Sign>,
    ack: bool,
    audio: Option<Device>,
    alarm: Option<(Session, Millis)>,
    started: Millis,
    last_tone: Millis,
    first_frame: Option<Millis>,
    speech: bool,
}

impl Desk {
    pub fn send<'a>(&mut self, event: Event<'a>) -> Vec<Command<'a>> {
        let Event {
            at, session, gates, ..
        } = event;
        let (state, out) = reduce(std::mem::take(&mut self.state), event);
        for command in &out {
            match *command {
                Command::Show(sign) => {
                    if self.sign.is_none() {
                        assert_eq!(sign, Sign::Waiting);
                        self.started = at;
                    }
                    self.sign = Some(sign);
                    if sign == Sign::Hearing {
                        self.speech = true;
                    }
                }
                Command::Hide => {
                    assert!(self.device.is_none() && self.audio.is_none());
                    self.sign = None;
                    self.alarm = None;
                }
                Command::Arm(due) => {
                    assert!(due > at && due <= self.started + 300_000);
                    self.alarm = Some((session, due));
                }
                Command::Open(ref permit) => {
                    assert!(self.device.is_none() && self.audio.is_none());
                    assert_eq!(self.sign, Some(Sign::Opening));
                    assert!(state.permits_open(permit, at, gates));
                    assert_eq!(permit.device.session, session);
                    if permit.device.attempt == 0 {
                        self.last_tone = at;
                        self.first_frame = None;
                    }
                    self.speech = false;
                    self.device = Some(permit.device);
                    self.ack = false;
                    self.opens += 1;
                }
                Command::Close(d, how) => {
                    if let Finish::Decode { samples } = how {
                        assert_eq!(self.device, Some(d));
                        assert_eq!(self.audio, Some(d));
                        assert_eq!(state.captured(), Some((d, 0..samples)));
                    }
                    if self.device == Some(d) {
                        self.device = None;
                    }
                }
                Command::Wipe(d) => {
                    assert_ne!(self.device, Some(d));
                    if self.audio == Some(d) {
                        self.audio = None;
                    }
                    self.wipes += 1;
                }
                Command::GiveWords { from, text, origin } => {
                    assert_eq!(origin, Origin::Heard);
                    assert!(self.device.is_none() && self.audio.is_none());
                    assert!(state.permits_delivery(from, at, gates));
                    assert!(!text.trim().is_empty());
                    let key = (session, from.turn.sequence);
                    assert!(!self.sent.contains(&key));
                    self.sent.push(key);
                    assert!(self.sent.iter().filter(|(s, _)| *s == session).count() < 10);
                }
                Command::ToneUp(_) | Command::ToneDown => assert!(self.device.is_none()),
            }
        }
        assert_eq!(state.alarm(), self.alarm);
        assert_eq!(state.sign(), self.sign);
        if let Some((d, span)) = state.captured() {
            assert_eq!(span.start, 0);
            assert!(!span.is_empty());
            if self.audio != Some(d) {
                assert!(self.audio.is_none() && self.ack);
                self.audio = Some(d);
                self.first_frame.get_or_insert(at);
                self.spans.push((d, span));
            } else {
                let last = &mut self.spans.last_mut().unwrap().1;
                assert!(span.end >= last.end);
                *last = span;
            }
        }
        if self.device.is_some() {
            assert!(self.sign.is_some());
            if !self.speech {
                assert!(at < self.last_tone + 8600);
                if let Some(first) = self.first_frame {
                    assert!(at < first + 8000);
                }
            }
        }
        if self.sign.is_some() {
            assert!(at < self.started + 300_000);
        }
        self.state = state;
        out
    }

    pub fn step<'a>(
        &mut self,
        at: Millis,
        session: Session,
        gates: Gates,
        input: Input<'a>,
    ) -> Vec<Command<'a>> {
        if let Input::Opened(d) = &input {
            if Some(*d) == self.device && !self.ack {
                self.opened += 1;
                self.ack = true;
            }
        }
        self.send(Event {
            at,
            session,
            gates,
            input,
        })
    }
}
