//! A spoken request is the person's own turn (#1786).
//!
//! The pure part of "say it, it happens": who the words are from ([`Source`]), when the microphone
//! may capture ([`MicGate`]), and the road from audio to a turn ([`SpokenPipeline`]: gate → VAD →
//! speech-to-text → [`SpokenTurn`]). `yantrik-ui` only wires it: it feeds frames from the sound card,
//! and sends the transcript through the Lens's own `dispatch`, marked as the person's words.
//!
//! Privacy, as rules in code:
//! - the gate is shut until push-to-talk, or follow mode right after a spoken turn, and it shuts
//!   again on its own (`FOLLOW_WINDOW`); there is no always-on listening and no wake word;
//! - audio is only ever held in memory for the utterance being recognised, and dropped when its
//!   transcript exists; nothing here writes a file or opens a socket;
//! - a mind receives [`SpokenTurn::text`] and never samples.

use std::time::{Duration, Instant};

use crate::voice::{SimpleVAD, VADEvent};

/// How long follow mode keeps the microphone open after a spoken turn.
pub const FOLLOW_WINDOW: Duration = Duration::from_secs(15);

/// Longest utterance kept for recognition (30 s at 16 kHz, Whisper's own window); speech beyond it ends the turn.
pub const MAX_UTTERANCE_SAMPLES: usize = 16_000 * 30;

/// Who the words of a turn are from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The person typed them at the Lens or chat.
    Typed,
    /// The person said them, after push-to-talk or in follow mode.
    Spoken,
    /// A program, a mind or a channel put them there (the shell's `send_message` on the socket).
    Program,
}

impl Source {
    /// Whether the words are the person's own. A mind's or a program's text never is.
    pub fn persons_own_words(self) -> bool {
        matches!(self, Source::Typed | Source::Spoken)
    }

    /// Whether the person used their voice (so a short plain-words reply may be spoken back).
    pub fn is_spoken(self) -> bool {
        self == Source::Spoken
    }
}

/// Why voice cannot work now, in one sentence for the Lens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    NoMicrophone,
    NoModel,
}

impl Unavailable {
    pub fn sentence(&self) -> &'static str {
        match self {
            Unavailable::NoMicrophone => "I can't hear you: this computer has no microphone I can use.",
            Unavailable::NoModel => "I can't hear you yet: the speech model isn't installed on this computer.",
        }
    }
}

/// Why the microphone is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    PushToTalk,
    Follow(Instant),
}

/// The only way audio gets in: shut unless the person pressed push-to-talk, or follow mode runs.
#[derive(Debug, Default)]
pub struct MicGate {
    open: Option<Why>,
}

impl MicGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// The person pressed Super+Space.
    pub fn push_to_talk(&mut self) {
        self.open = Some(Why::PushToTalk);
    }

    /// A spoken turn just ended: listen for the next one for [`FOLLOW_WINDOW`], then shut.
    pub fn follow_after_spoken_turn(&mut self, now: Instant) {
        self.open = Some(Why::Follow(now + FOLLOW_WINDOW));
    }

    /// Shut it (Escape, the turn's end, an error).
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Whether the microphone may capture at `now`. Follow mode runs out by itself.
    pub fn is_open(&mut self, now: Instant) -> bool {
        if let Some(Why::Follow(until)) = self.open {
            if now >= until {
                self.open = None;
            }
        }
        self.open.is_some()
    }

    /// Extend follow mode while the person is still talking.
    fn keep_following(&mut self, now: Instant) {
        if matches!(self.open, Some(Why::Follow(_))) {
            self.open = Some(Why::Follow(now + FOLLOW_WINDOW));
        }
    }
}

/// Speech-to-text, as the pipeline needs it (16 kHz mono f32). `WhisperEngine` is one.
pub trait Transcribe {
    fn transcribe(&self, pcm_16k: &[f32]) -> Result<String, String>;
}

/// What the person said, ready to go to the chosen mind as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenTurn {
    pub text: String,
}

impl SpokenTurn {
    pub const SOURCE: Source = Source::Spoken;
}

/// What one frame did.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing captured (gate shut, or no speech yet).
    Idle,
    /// Speech is being captured: the light is on.
    Listening,
    /// The person finished and the words were recognised.
    Turn(SpokenTurn),
    /// The person finished but nothing was recognised.
    Nothing,
    /// Recognition failed.
    Failed(String),
}

/// Gate → VAD → STT.
pub struct SpokenPipeline<T: Transcribe> {
    pub gate: MicGate,
    vad: SimpleVAD,
    stt: T,
    buffer: Vec<f32>,
}

impl<T: Transcribe> SpokenPipeline<T> {
    /// `chunk_ms`: how long each frame passed to [`feed`](Self::feed) is.
    pub fn new(stt: T, chunk_ms: u64) -> Self {
        Self { gate: MicGate::new(), vad: SimpleVAD::new(0.01, 700, chunk_ms, 150), stt, buffer: Vec::new() }
    }

    /// One frame of 16 kHz mono audio. With the gate shut the frame is dropped unseen.
    pub fn feed(&mut self, frame: &[f32], now: Instant) -> Step {
        if !self.gate.is_open(now) {
            self.buffer.clear();
            self.vad.reset();
            return Step::Idle;
        }
        match self.vad.process_chunk(frame) {
            VADEvent::Speech | VADEvent::Silence => {
                if self.vad.is_in_speech() {
                    self.buffer.extend_from_slice(frame);
                    self.gate.keep_following(now);
                    if self.buffer.len() < MAX_UTTERANCE_SAMPLES {
                        return Step::Listening;
                    }
                } else {
                    return Step::Idle;
                }
            }
            VADEvent::EndOfSpeech => self.buffer.extend_from_slice(frame),
        }
        // The utterance is over: recognise it, then drop the audio.
        let pcm = std::mem::take(&mut self.buffer);
        self.vad.reset();
        let out = self.stt.transcribe(&pcm);
        drop(pcm);
        match out {
            Ok(t) if t.trim().is_empty() => Step::Nothing,
            Ok(t) => Step::Turn(SpokenTurn { text: t.trim().to_string() }),
            Err(e) => Step::Failed(e),
        }
    }
}

/// The line "What left this machine" carries when the microphone was used today.
pub const MIC_LINE: &str = "The microphone was used on this machine only; no audio was kept or sent.";

/// A reply is spoken back only when it is a few plain words: no code, list, table, link or trail of
/// tool calls, and short. Anything else stays on the screen. Returns the text to speak.
pub fn plain_reply_for_speech(reply: &str) -> Option<String> {
    let t = reply.trim();
    let plain = !t.is_empty()
        && t.chars().count() <= 300
        && !t.contains("```")
        && !t.contains("http")
        && !t.contains('|')
        && !t.lines().any(|l| {
            let l = l.trim_start();
            l.starts_with(['-', '*', '#', '>']) || l.chars().next().is_some_and(|c| c.is_ascii_digit()) && l.contains(". ")
        });
    plain.then(|| t.replace(['*', '_', '`'], ""))
}

/// Read a 16-bit PCM mono WAV into f32 samples and its sample rate (the test hook's input; no audio is kept).
pub fn read_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut pos, mut rate, mut channels, mut bits) = (12, 0u32, 0u16, 0u16);
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = pos + 8;
        let end = (body + len).min(bytes.len());
        if id == b"fmt " && end - body >= 16 {
            let f = &bytes[body..end];
            if u16::from_le_bytes([f[0], f[1]]) != 1 {
                return Err("only 16-bit PCM WAV is read".into());
            }
            channels = u16::from_le_bytes([f[2], f[3]]);
            rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
            bits = u16::from_le_bytes([f[14], f[15]]);
        } else if id == b"data" {
            if bits != 16 || channels == 0 || rate == 0 {
                return Err("only 16-bit PCM WAV is read".into());
            }
            let s: Vec<i16> = bytes[body..end].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
            let mono = s.chunks(channels as usize).map(|c| c.iter().map(|&v| v as f32).sum::<f32>() / channels as f32 / 32768.0).collect();
            return Ok((mono, rate));
        }
        pos = body + len + (len & 1);
    }
    Err("the WAV has no audio".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Says "open the notes app" for any audio that has a voice-sized signal in it, and records how much it was given.
    struct Fake(RefCell<Vec<usize>>);
    impl Transcribe for Fake {
        fn transcribe(&self, pcm: &[f32]) -> Result<String, String> {
            self.0.borrow_mut().push(pcm.len());
            Ok(if pcm.iter().any(|s| s.abs() > 0.05) { " Open the Notes app. ".into() } else { String::new() })
        }
    }

    /// Synthetic recording: 0.3 s silence, 1.5 s of a 220 Hz tone in 4 Hz syllables, 1 s silence, 16 kHz, as a 16-bit mono WAV.
    /// Generated here, so there is no recording to license; it stands in for speech's energy shape only.
    fn synthetic_wav() -> Vec<u8> {
        let rate = 16_000u32;
        let mut s: Vec<i16> = vec![0; (rate as f32 * 0.3) as usize];
        for i in 0..(rate as f32 * 1.5) as usize {
            let t = i as f32 / rate as f32;
            let env = if (t * 4.0).fract() < 0.8 { 1.0 } else { 0.0 };
            s.push((env * 0.4 * (2.0 * std::f32::consts::PI * 220.0 * t).sin() * 32767.0) as i16);
        }
        s.extend(std::iter::repeat(0).take(rate as usize));
        let mut w = Vec::new();
        w.extend(b"RIFF");
        w.extend(((36 + s.len() * 2) as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(rate.to_le_bytes());
        w.extend((rate * 2).to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend(((s.len() * 2) as u32).to_le_bytes());
        for v in s {
            w.extend(v.to_le_bytes());
        }
        w
    }

    fn run(p: &mut SpokenPipeline<Fake>, pcm: &[f32]) -> Vec<Step> {
        let now = Instant::now();
        pcm.chunks(320).map(|c| p.feed(c, now)).filter(|s| *s != Step::Idle && *s != Step::Listening).collect()
    }

    #[test]
    fn a_recording_through_vad_and_stt_becomes_the_persons_spoken_turn_with_the_right_text() {
        let (pcm, rate) = read_wav(&synthetic_wav()).unwrap();
        assert_eq!(rate, 16_000);
        let mut p = SpokenPipeline::new(Fake(RefCell::new(vec![])), 20);
        p.gate.push_to_talk();
        let steps = run(&mut p, &pcm);
        assert_eq!(steps, vec![Step::Turn(SpokenTurn { text: "Open the Notes app.".into() })]);
        assert!(SpokenTurn::SOURCE.persons_own_words() && SpokenTurn::SOURCE.is_spoken());
        assert_eq!(p.stt.0.borrow().len(), 1, "one utterance, recognised once");
    }

    #[test]
    fn with_the_microphone_closed_nothing_captures() {
        let (pcm, _) = read_wav(&synthetic_wav()).unwrap();
        let mut p = SpokenPipeline::new(Fake(RefCell::new(vec![])), 20);
        assert!(run(&mut p, &pcm).is_empty());
        assert!(p.stt.0.borrow().is_empty(), "the model was never given a sample");
        assert!(p.buffer.is_empty());
        // Follow mode ends by itself; after it, nothing captures again.
        let t0 = Instant::now();
        p.gate.follow_after_spoken_turn(t0);
        assert!(p.gate.is_open(t0 + Duration::from_secs(14)));
        assert!(!p.gate.is_open(t0 + FOLLOW_WINDOW));
        assert_eq!(p.feed(&pcm[..320], t0 + FOLLOW_WINDOW), Step::Idle);
        p.gate.push_to_talk();
        p.gate.close();
        assert!(!p.gate.is_open(t0));
    }

    #[test]
    fn only_the_person_speaks_for_the_person() {
        // The check `show_app`/`show_to_person` makes: the person's words, typed or spoken.
        assert!(Source::Typed.persons_own_words());
        assert!(Source::Spoken.persons_own_words());
        assert!(!Source::Program.persons_own_words(), "a program's send_message is still not the person");
        assert!(!Source::Typed.is_spoken() && !Source::Program.is_spoken());
    }

    #[test]
    fn only_a_few_plain_words_are_spoken_back() {
        assert_eq!(plain_reply_for_speech("Opened Notes for you.").as_deref(), Some("Opened Notes for you."));
        assert!(plain_reply_for_speech("```rust\nfn x(){}\n```").is_none());
        assert!(plain_reply_for_speech("- one\n- two").is_none());
        assert!(plain_reply_for_speech("See https://example.org").is_none());
        assert!(plain_reply_for_speech(&"word ".repeat(100)).is_none());
        assert!(plain_reply_for_speech("  ").is_none());
    }

    #[test]
    fn silence_after_push_to_talk_is_nothing_and_the_missing_pieces_are_said_in_one_sentence() {
        let mut p = SpokenPipeline::new(Fake(RefCell::new(vec![])), 20);
        p.gate.push_to_talk();
        assert!(run(&mut p, &vec![0.0; 16_000]).is_empty(), "silence never reaches the model");
        for u in [Unavailable::NoMicrophone, Unavailable::NoModel] {
            assert_eq!(u.sentence().matches('.').count(), 1, "one sentence");
        }
        assert!(read_wav(b"nope").is_err());
    }
}
