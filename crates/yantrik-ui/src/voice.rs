//! One press, one local transcription, one ordinary Lens turn (#1786).
//! Capture and recognition start together. Only the background owner can retain a model.

mod hearing;
mod input;
pub(crate) mod memory;
pub(crate) use hearing::{begin_shutdown, wait_until};
pub(crate) use memory::on_snapshot;
pub mod shortcut;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use yantrik_companion::config::VoiceConfig;
use yantrik_companion::voice::mic_gate::MicRead;
use yantrik_companion::voice::{Utterance, VADEvent};
#[cfg(test)]
use yantrik_ml::WhisperEngine;

use crate::wire::shell_overlays::{Overlay, OverlayCoordinator};
use crate::App;
use input::Input;

// Each press belongs to the current privacy interval. A quick lock/unlock or Private
// on/off during model loading, STT or delivery must never resume an older session.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn disarm() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    hearing::retire();
}

#[derive(Clone, Copy)]
struct Ticket(u64);

impl Ticket {
    fn current() -> Self {
        Self(GENERATION.load(Ordering::SeqCst))
    }

    fn valid(self) -> bool {
        !hearing::ending()
            && !crate::session_lock::is_locked()
            && !crate::private_mode::is_on()
            && self.0 == GENERATION.load(Ordering::SeqCst)
    }
}

// Only a time, in process memory. The receipt never needs a transcript or any audio.
static LAST_MIC_USE: AtomicU64 = AtomicU64::new(0);

pub fn mic_used_since(start: u64) -> bool {
    let at = LAST_MIC_USE.load(Ordering::Relaxed);
    at != 0 && at >= start
}

/// Suppress read-aloud for the entire voice turn, including preparation and waiting after the microphone closes.
static MIC_OPEN: AtomicBool = AtomicBool::new(false);

pub fn mic_open() -> bool {
    MIC_OPEN.load(Ordering::SeqCst)
}

const PREPARING: i32 = 2;
const LISTENING: i32 = 0;
const TRANSCRIBING: i32 = 1;

#[derive(Default, Clone)]
pub struct Voice {
    // A late completion after Cancel must not clear the next recording's UI.
    latest: Arc<AtomicU64>,
}

fn mind() -> Option<String> {
    crate::wire::harness::host().map(|host| host.active_id())
}

fn hide(ui: &App) {
    MIC_OPEN.store(false, Ordering::SeqCst);
    ui.set_voice_active(false);
    ui.set_voice_transcribed("".into());
}

/// The key works from inside any app, and the sign that the microphone is on is in the Lens: behind that app nobody
/// saw it (541, 25 December). As Super+K comes forward. Off the UI thread: it starts a process.
fn come_forward() {
    if shortcut::focus_chat() {
        return;
    }
    crate::wire::open_screens::note_current(); // the raise is on another thread, which cannot read the page
    std::thread::spawn(|| {
        if let Err(why) = crate::windows::raise_shell() {
            tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why.to_string()), "the voice key was pressed, but the Lens could not come in front");
        }
    });
}

pub fn cancel(ui: &App) {
    // Ordinary Cancel may keep a ready model if no audio was sent.
    GENERATION.fetch_add(1, Ordering::SeqCst);
    hide(ui);
}

impl Voice {
    pub fn press(&self, ui: &App, config: &VoiceConfig, locale: String) {
        use slint::ComponentHandle;
        // The voice key ends what is being read aloud, at once and before the microphone opens: it never listens while the
        // desktop speaks, and speaking again starts listening (#2111).
        crate::aloud_shell::quiet();
        let via = if FROM_SHORTCUT.swap(false, Ordering::SeqCst) {
            yantrik_say::heard::Via::Shortcut
        } else {
            set_key(yantrik_say::heard::Key::Unseen);
            yantrik_say::heard::Via::MicButton
        };
        if ui.get_voice_active() {
            cancel(ui);
            return;
        }
        if ui.get_current_screen() != 1 || crate::session_lock::is_locked() {
            return;
        }
        if !OverlayCoordinator::make_room(ui, Overlay::Lens) {
            return;
        }
        let weak = ui.as_weak();
        ui.set_lens_chat_mode(true);
        ui.set_lens_open(true);
        if via == yantrik_say::heard::Via::Shortcut {
            come_forward();
        }
        if crate::private_mode::is_on() {
            crate::streaming::say(&weak, None, "desktop", "Voice is off in Private mode.");
            return;
        }

        GENERATION.fetch_add(1, Ordering::SeqCst);
        let ticket = Ticket::current();
        self.latest.store(ticket.0, Ordering::SeqCst);
        let latest = self.latest.clone();
        let chosen = mind();
        ui.set_voice_state(PREPARING);
        ui.set_voice_transcribed("".into());
        MIC_OPEN.store(true, Ordering::SeqCst);
        ui.set_voice_active(true);
        let config = config.clone();
        let worker = weak.clone();
        let started = std::thread::Builder::new().name("voice-turn".into()).spawn(move || {
            let result = recognize(&locale, &config, &worker, ticket, via);
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                let Some(ui) = worker.upgrade() else { return };
                if latest.load(Ordering::SeqCst) != ticket.0 {
                    return;
                }
                hide(&ui);
                if !ticket.valid() || !ui.get_lens_open() || ui.get_current_screen() != 1 {
                    return;
                }
                match result {
                    Ok(heard) if heard.text.trim_start().starts_with('/') => {
                        crate::streaming::say(&worker, None, "desktop", "Type slash commands in the Lens.");
                    }
                    Ok(heard) if mind() == chosen => {
                        // Keep the same queue, person-turn checks, narration and receipts as typing. This is the
                        // only place a press of the key becomes words the plain-command lane may take (#1945):
                        // one whole utterance, scored by the engine, over a bar that has been measured.
                        let sure = yantrik_say::heard::judge(yantrik_say::heard::MEASURED_BAR, heard.confidence, &heard.listened, &heard.text);
                        send_pressed(heard.text, sure, |words| ui.invoke_send_message(words.into()));
                    }
                    Ok(_) => crate::streaming::say(&worker, None, "desktop",
                        "The selected mind changed, so I discarded the voice request."),
                    Err(why) => crate::streaming::say(&worker, None, "desktop", why),
                }
            });
        });
        if started.is_err() {
            hide(ui);
            crate::streaming::say(&weak, None, "desktop", "I couldn’t start voice.");
        }
    }
}

fn send_spoken<T>(text: String, send: impl FnOnce(String) -> T) -> T {
    crate::turn_source::spoken(|| send(text))
}

/// A press of the key's transcript: `Some` only when it is sure (`heard::judge`), and then the lane may take it.
/// Anything else is spoken as before and goes to the mind.
fn send_pressed<T>(text: String, sure: Option<yantrik_say::heard::Sure>, send: impl FnOnce(String) -> T) -> T {
    crate::turn_source::mic_press(|| match sure {
        Some(sure) => crate::turn_source::spoken_from_press(sure, || send(text)),
        None => send_spoken(text, send),
    })
}

/// When the last press's speech ended: only a time, in process memory, like `LAST_MIC_USE`. The shell logs how long it
/// took from here to the act of a plain command (#1945).
static SPEECH_ENDED: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn since_speech_ended() -> Option<Duration> {
    SPEECH_ENDED.lock().ok().and_then(|at| at.map(|t| t.elapsed()))
}

/// What a press of the key came to: the words, how sure the engine is of them, and what was seen of the
/// listening (the key, the quiet before the first word, the sound this machine played). Whether that was one
/// whole utterance is `Listened::whole`, in `yantrik-say`, where it is tested.
struct Heard {
    text: String,
    confidence: Option<yantrik_say::heard::Confidence>,
    listened: yantrik_say::heard::Listened,
}

/// Whether a look at this machine's sound is out. One for the shell, not for each press: a `pactl` that never
/// answers holds one thread, and the presses after it have no answer, which is not silence.
static LOOKING: std::sync::LazyLock<Arc<std::sync::atomic::AtomicBool>> = std::sync::LazyLock::new(Default::default);

/// Set by the shortcut's path just before it starts a press, and taken by that press. The Lens's microphone
/// button starts the same press without it, and is never sure (`Via::MicButton`).
static FROM_SHORTCUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the shell knows of the push-to-talk key for the listening that goes on: `Down` when the key began it by being
/// held, `Up` once it was let go, and `Unseen` for a tap, for the Lens's button and for a compositor that sends
/// one event only. The UI thread writes it (`shortcut::apply`), the listening reads it.
static KEY: Mutex<yantrik_say::heard::Key> = Mutex::new(yantrik_say::heard::Key::Unseen);

fn set_key(key: yantrik_say::heard::Key) {
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = key;
}

pub(crate) fn from_shortcut(key: yantrik_say::heard::Key) {
    set_key(key);
    FROM_SHORTCUT.store(true, Ordering::SeqCst);
}

/// The key came up. Only a listening that began with it down learns of it.
fn key_released(held_ms: u32) {
    use yantrik_say::heard::Key;
    let mut key = KEY.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*key, Key::Down) {
        *key = Key::Up { held_ms };
    }
}

fn key_now() -> yantrik_say::heard::Key {
    *KEY.lock().unwrap_or_else(|e| e.into_inner())
}

fn progress(ui: &slint::Weak<App>, ticket: Ticket, phase: i32, prefix: &str) {
    let weak = ui.clone();
    let text = prefix.to_owned();
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = weak.upgrade() {
            if ticket.valid() && ui.get_voice_active() {
                ui.set_voice_state(phase);
                ui.set_voice_transcribed(text.into());
            }
        }
    });
}

const CANCELLED: &str = "Voice was cancelled.";
const MODEL_MISSING: &str = "Offline speech is unavailable. You can type instead.";
const NO_SPEECH: &str = yantrik_say::heard::NO_SPEECH_30S;

enum Stop {
    /// The key was let go after being held.
    Released,
    SpeechEnd,
    Cap,
    Cancel,
    InputClosed,
    Overflow,
}

/// Until speech ends, as a press that is not held does.
#[cfg(test)]
fn listen(utterance: &mut Utterance, last_voice: &mut Instant, read: impl FnMut() -> MicRead) -> Stop {
    listen_keyed(utterance, last_voice, || yantrik_say::heard::Key::Unseen, read)
}

/// Listen as the key says (`heard::step`): while it is held only the release ends it, and a pause inside is not
/// the end of the sentence; a short press, or a key the shell cannot see, until the detector hears quiet.
fn listen_keyed(
    utterance: &mut Utterance,
    last_voice: &mut Instant,
    mut key: impl FnMut() -> yantrik_say::heard::Key,
    mut read: impl FnMut() -> MicRead,
) -> Stop {
    use yantrik_say::heard::{listen_for, step, Ended};
    let mut mode = listen_for(key());
    loop {
        let mut quiet_ended = false;
        match read() {
            MicRead::Pending => std::thread::sleep(Duration::from_millis(20)),
            MicRead::Expired => return Stop::Cap,
            MicRead::Closed => return Stop::InputClosed,
            MicRead::Overflow => return Stop::Overflow,
            MicRead::Audio(chunk) => match utterance.push(&zeroize::Zeroizing::new(chunk)) {
                VADEvent::Speech => *last_voice = Instant::now(),
                VADEvent::EndOfSpeech => quiet_ended = true,
                VADEvent::Silence => {}
            },
        }
        let (next, ended) = step(mode, key(), quiet_ended);
        mode = next;
        match ended {
            Some(Ended::Released) => {
                return take_tail(utterance, &mut read);
            }
            Some(_) => return Stop::SpeechEnd,
            None => {}
        }
    }
}

/// After the release, the engine is given [`heard::TAIL_MS`](yantrik_say::heard::TAIL_MS) more, and then what the
/// device still holds: the last word is often said as the key goes up. Speech still going at the end of it is
/// seen by `Utterance::speech_at_end` and makes the utterance not whole. A tail that the 30 s or the device cut
/// short is that, and not a release: what was said may be missing its end.
fn take_tail(utterance: &mut Utterance, read: &mut impl FnMut() -> MicRead) -> Stop {
    let until = Instant::now() + Duration::from_millis(yantrik_say::heard::TAIL_MS as u64);
    // What the device still holds comes after the time is up: stop at the first read with nothing in it.
    for _ in 0..1000 {
        match read() {
            MicRead::Audio(chunk) => {
                utterance.push(&zeroize::Zeroizing::new(chunk));
            }
            MicRead::Pending if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            MicRead::Pending => return Stop::Released,
            MicRead::Expired => return Stop::Cap,
            MicRead::Closed => return Stop::InputClosed,
            MicRead::Overflow => return Stop::Overflow,
        }
    }
    // A device that never runs dry: nobody knows where the sentence ended.
    Stop::Cap
}

fn finish_listening(utterance: Utterance, stop: Stop, valid: bool) -> Result<Vec<f32>, &'static str> {
    // Disarming wins even when the callback saw the deadline or the last frame first.
    let stop = if valid { stop } else { Stop::Cancel };
    let reason = match stop {
        Stop::Released => "key released",
        Stop::SpeechEnd => "speech end",
        Stop::Cap => "cap",
        Stop::Cancel => "cancel",
        Stop::InputClosed => "input closed",
        Stop::Overflow => "input overflow",
    };
    tracing::info!(floor = utterance.noise_floor(), threshold = utterance.threshold(), reason_kind = reason, "Voice listening stopped");
    match stop {
        Stop::Cancel => Err(CANCELLED),
        Stop::Overflow => Err(hearing::INCOMPLETE),
        Stop::InputClosed => Err("The microphone stopped before I heard a complete request."),
        Stop::Cap if !utterance.has_clear_speech() => Err(NO_SPEECH),
        // A held press keeps every frame, so "something was kept" no longer means someone spoke: the detector says.
        Stop::Released if utterance.quiet_before_ms().is_none() => Err(yantrik_say::heard::nothing_heard_said(yantrik_say::heard::Ended::Released)),
        Stop::Released | Stop::SpeechEnd | Stop::Cap => {
            let speech = utterance.into_samples();
            if speech.is_empty() { Err(NO_SPEECH) } else { Ok(speech) }
        }
    }
}

fn recognize(
    locale: &str,
    config: &VoiceConfig,
    ui: &slint::Weak<App>,
    ticket: Ticket,
    via: yantrik_say::heard::Via,
) -> Result<Heard, &'static str> {
    // A quick cancel and re-press must not leave two input streams open.
    static CAPTURE: Mutex<()> = Mutex::new(());
    let capture = CAPTURE.lock().map_err(|_| CANCELLED)?;
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    let too_late = || yantrik_say::heard::let_go_before_open(key_now());
    if too_late() {
        return Err(yantrik_say::heard::NOT_READY);
    }
    let turn = hearing::begin(ticket, locale, config, ui)?;
    turn.check_load()?;
    let input = Input::open(ticket).map_err(|err| {
        tracing::warn!(kind = yantrik_ipc_transport::service_kind(&err.to_string()), "Voice input unavailable");
        "Check that a microphone is connected and available."
    })?;
    LAST_MIC_USE.store(chrono::Utc::now().timestamp().max(0) as u64, Ordering::Relaxed);
    if too_late() {
        return Err(yantrik_say::heard::NOT_READY);
    }
    turn.check_load()?;
    progress(ui, ticket, LISTENING, "");
    // A held press gives the engine every frame from the microphone's opening; a tap, or a key the shell cannot
    // see, keeps its speech with at least 300 ms before it (#1945, round 3).
    let held_key = matches!(key_now(), yantrik_say::heard::Key::Down);
    let keep = if held_key { yantrik_say::capture::Keep::All } else { yantrik_say::capture::Keep::Speech };
    let mut utterance = Utterance::keeping(config.silence_threshold, config.silence_duration_ms, keep);
    utterance.reserve_turn(input.rate);
    let mut last_voice = Instant::now();
    // Looks at this machine's sound from the moment the microphone is open, from a thread of its own and only when
    // the key was seen held (a tap never looks): a video, or our own speech, makes the utterance not sure; a look
    // that could not be made, or never answered, is not silence.
    let mut lookout = yantrik_say::lookout::Lookout::new(
        std::sync::Arc::new(yantrik_os::audio::sound_playing),
        LOOKING.clone(),
        held_key,
    );
    let mut held_ms = None;
    let mut loading = Ok(());
    // The natural voice loads beside the ears, after them: when they are ready, or when the microphone has closed (#2111, 1b).
    let mut prepared = false;
    let stop = listen_keyed(
        &mut utterance,
        &mut last_voice,
        || {
            let key = key_now();
            if let yantrik_say::heard::Key::Up { held_ms: ms } = key {
                held_ms = Some(ms);
            }
            key
        },
        || {
            lookout.poll(Instant::now());
            loading = turn.check_load();
            if !prepared && turn.loaded() {
                prepared = true;
                crate::aloud_shell::prepare_voice();
            }
            if ticket.valid() && loading.is_ok() { input.read() } else { MicRead::Closed }
        },
    );
    let looks = lookout.finish();
    let rate = input.rate;
    drop(input);
    drop(capture);
    if !prepared && loading.is_ok() {
        crate::aloud_shell::prepare_voice();
    }
    loading?;
    // Quiet before the first word is counted in the detector's own frames, not digital zeros.
    let quiet_before_ms = utterance.quiet_before_ms();
    let speech_at_end = utterance.speech_at_end();
    let ended = match &stop {
        Stop::Released if ticket.valid() => yantrik_say::heard::Ended::Released,
        Stop::SpeechEnd if ticket.valid() => yantrik_say::heard::Ended::Quiet,
        Stop::Cap if ticket.valid() => yantrik_say::heard::Ended::Cap,
        Stop::InputClosed if ticket.valid() => yantrik_say::heard::Ended::InputClosed,
        _ => yantrik_say::heard::Ended::Cancel,
    };
    let listened = yantrik_say::heard::Listened {
        via,
        held_ms,
        ended,
        quiet_before_ms,
        sound: yantrik_say::heard::sound_of(looks),
        speech_at_end,
    };
    if let Ok(mut at) = SPEECH_ENDED.lock() {
        *at = Some(Instant::now());
    }
    let speech = finish_listening(utterance, stop, ticket.valid())?;
    let pcm = if rate == 16_000 {
        speech
    } else {
        let speech = zeroize::Zeroizing::new(speech);
        resample(&speech, rate, 16_000).map_err(|_| "I couldn’t convert the microphone audio.")?
    };
    let audio_ms = pcm.len() / 16;
    let (text, confidence) = turn.finish(pcm, ticket, ui)?;
    tracing::info!(
        audio_ms,
        since_last_voiced_chunk_ms = last_voice.elapsed().as_millis() as u64,
        "Voice transcription timing"
    );
    if text.trim().is_empty() {
        return Err("I didn’t catch that.");
    }
    Ok(Heard { text, confidence, listened })
}

fn resample(samples: &[f32], source_rate: u32, target_rate: u32) -> anyhow::Result<Vec<f32>> {
    use rubato::{FftFixedInOut, Resampler};
    let mut converter = FftFixedInOut::<f32>::new(
        source_rate as usize, target_rate as usize, 1024, 1,
    )?;
    let frames = samples.len() * target_rate as usize / source_rate as usize;
    let delay = converter.output_delay();
    let size = converter.input_frames_next();
    let out = converter.output_frames_max();
    let mut pcm = zeroize::Zeroizing::new(Vec::with_capacity(frames + delay + 2 * out));
    let mut padded = zeroize::Zeroizing::new(vec![0.0f32; size]);
    let mut output = zeroize::Zeroizing::new(vec![0.0f32; out]);
    // Own and wipe the conversion buffers, including the zero-padded tail.
    for block in samples.chunks(size).chain(std::iter::once(&[][..])) {
        if pcm.len() >= frames + delay { break; }
        padded.fill(0.0);
        padded[..block.len()].copy_from_slice(block);
        let (_, n) = converter.process_into_buffer(&[&padded[..]], &mut [&mut output[..]], None)?;
        pcm.extend_from_slice(&output[..n]);
    }
    Ok(pcm[delay..delay + frames].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic "Open the Notes app." Microsoft David Desktop, System.Speech,
    // rate -2, mono signed PCM16 at 16 kHz, padded with silence to 3 seconds.
    // Test input only. There is no file-to-command endpoint in the shell.
    fn recorded_request() -> Vec<f32> {
        recorded_in_room(0.0, 0).0
    }

    fn recorded_in_room(noise_rms: f32, skip_frames: usize) -> (Vec<f32>, usize) {
        use yantrik_companion::voice::mic_gate::MicGate;
        let wav = include_bytes!("voice/open-notes.wav");
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[36..40], b"data");
        let mut utterance = Utterance::new(0.01, 800);
        let start = Instant::now();
        let mut gate = MicGate::push_to_talk(start, 16_000);
        // Deterministic signs give exactly the requested noise RMS in every frame.
        let mut seed = 42u32;
        for (i, frame) in wav[44..].chunks_exact(3200).skip(skip_frames).enumerate() {
            let now = start + Duration::from_millis(100 * i as u64);
            gate.accept(now, frame.chunks_exact(2).map(|pair| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = if seed >> 31 == 0 { noise_rms } else { -noise_rms };
                i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32_768.0 + noise
            }));
            let chunk = gate.chunk(now, 1600).unwrap();
            if utterance.push(&chunk) == VADEvent::EndOfSpeech {
                gate.close();
                return (utterance.into_samples(), (i + 1) * 100);
            }
        }
        panic!("no complete utterance");
    }

    #[test]
    fn recorded_speech_ends_over_steady_webcam_noise() {
        // The last syllable of "app" is in the 1.1–1.2 s frame of the clean WAV.
        let (frames, end_ms) = recorded_in_room(0.025, 0);
        assert!((1200..=1200 + 800 + 300).contains(&end_ms), "ended at {end_ms} ms");
        assert_eq!(frames.len(), (end_ms - 100) * 16, "lost the first voiced frame");
    }

    #[test]
    fn recorded_speech_starts_immediately_without_losing_the_first_word() {
        // Skip the first quiet 100 ms so calibration starts on "Open".
        for noise in [0.0, 0.025] {
            let (frames, end_ms) = recorded_in_room(noise, 1);
            assert!((1100..=1100 + 800 + 300).contains(&end_ms));
            assert_eq!(frames.len(), end_ms * 16);
        }
    }

    // A simulated clock runs a whole press through the device gate and the
    // worker, without a microphone, sleeps, model, or live privacy switch.
    fn at_cap(level: impl Fn(usize) -> f32, valid: bool) -> Result<Vec<f32>, &'static str> {
        use yantrik_companion::voice::mic_gate::MicGate;
        let start = Instant::now();
        let mut gate = MicGate::push_to_talk(start, 100);
        let mut utterance = Utterance::new(0.01, 800);
        let mut i = 0;
        let stop = listen(&mut utterance, &mut Instant::now(), || {
            assert!(i <= 300);
            let now = start + Duration::from_millis(i * 100);
            gate.accept(now, [level(i as usize); 10].into_iter());
            i += 1;
            gate.read(now, 10)
        });
        assert!(matches!(stop, Stop::Cap));
        finish_listening(utterance, stop, valid)
    }

    #[test]
    fn cap_finishes_only_in_press_speech_and_explains_background_noise() {
        let room = |i: usize| [0.020, 0.023, 0.029][i % 3];
        let speaking = |i| if i >= 290 { 0.12 } else { room(i) };
        assert_eq!(at_cap(speaking, true).unwrap(), [0.12; 100]);
        assert_eq!(at_cap(room, true), Err(NO_SPEECH));
        assert_eq!(at_cap(speaking, false), Err(CANCELLED));
    }

    #[test]
    fn cap_rejects_marginal_noise_before_transcription() {
        // 0.070 exceeds the 0.0625 speech threshold but never clears 1.5 times it.
        let marginal = |i| if i < 10 { 0.025 } else { 0.070 };
        assert_eq!(at_cap(marginal, true).err(), Some(NO_SPEECH));
    }

    #[test]
    fn cap_rejects_a_loud_constant_level_from_the_start() {
        assert_eq!(at_cap(|_| 0.12, true).err(), Some(NO_SPEECH));
    }

    #[test]
    fn cap_accepts_a_clear_frame_during_the_replayed_first_word() {
        let request = |i| if i == 1 { 0.12 } else { 0.055 };
        assert_eq!(at_cap(request, true).unwrap().len(), 3000);
    }

    /// A held key: a pause of a second inside is not the end of the sentence, and only the release ends it (#1945).
    #[test]
    fn a_held_key_listens_through_a_pause_and_stops_at_the_release() {
        use yantrik_say::heard::Key;
        let mut u = Utterance::new(0.01, 800);
        let frame = std::cell::Cell::new(0usize);
        // 3 quiet frames, speech, a pause of 12 frames (1.2 s, over the 0.8 s that ends a sentence), speech again, then the release.
        let level = |i: usize| match i {
            0..=2 => 0.025,
            3..=7 => 0.12,
            8..=19 => 0.025,
            _ => 0.12,
        };
        let stop = listen_keyed(
            &mut u,
            &mut Instant::now(),
            || if frame.get() >= 30 { Key::Up { held_ms: 3000 } } else { Key::Down },
            || {
                let i = frame.get();
                frame.set(i + 1);
                // A frame that was on its way at the release, and then the device is empty.
                if i > 30 { MicRead::Pending } else { MicRead::Audio(vec![level(i); 10]) }
            },
        );
        assert!(matches!(stop, Stop::Released), "the pause did not end it");
        assert_eq!(u.quiet_before_ms(), Some(300));
    }

    /// After the release the engine is given 400 ms more and what the device still holds; a word said as the key
    /// goes up is in the sound, and speech still going at the end makes the utterance not whole.
    #[test]
    fn the_tail_after_the_release_is_taken_in_and_speech_at_its_end_is_seen() {
        use yantrik_say::capture::Keep;
        use yantrik_say::heard::Key;
        for (tail_level, at_end) in [(0.025, false), (0.12, true)] {
            let mut u = Utterance::keeping(0.01, 800, Keep::All);
            let frame = std::cell::Cell::new(0usize);
            let stop = listen_keyed(
                &mut u,
                &mut Instant::now(),
                || if frame.get() >= 12 { Key::Up { held_ms: 1200 } } else { Key::Down },
                || {
                    let i = frame.get();
                    frame.set(i + 1);
                    match i {
                        0..=2 => MicRead::Audio(vec![0.025; 10]),
                        3..=11 => MicRead::Audio(vec![0.12; 10]),
                        // What the device still holds after the release: three frames, then nothing.
                        12..=14 => MicRead::Audio(vec![tail_level; 10]),
                        _ => MicRead::Pending,
                    }
                },
            );
            assert!(matches!(stop, Stop::Released));
            assert!(frame.get() >= 16, "what the device held was read, and the tail waited out");
            assert_eq!(u.speech_at_end(), at_end);
            assert_eq!(u.into_samples().len(), 15 * 10, "every frame, the tail too");
        }
    }

    /// The 30 s or a lost device inside the tail is not a release, so the sentence is never taken for whole.
    #[test]
    fn a_tail_that_is_cut_short_is_not_a_release() {
        use yantrik_say::heard::Key;
        for (end, expired) in [(MicRead::Expired, true), (MicRead::Closed, false)] {
            let mut u = Utterance::new(0.01, 800);
            let mut reads = vec![end, MicRead::Audio(vec![0.12; 10]), MicRead::Audio(vec![0.12; 10])];
            let stop = listen_keyed(&mut u, &mut Instant::now(), {
                let mut asked = 0;
                move || { asked += 1; if asked > 1 { Key::Up { held_ms: 1200 } } else { Key::Down } }
            }, || reads.pop().unwrap_or(MicRead::Pending));
            assert!(if expired { matches!(stop, Stop::Cap) } else { matches!(stop, Stop::InputClosed) });
        }
    }

    /// A hold in which nothing was said keeps every frame, so it must not be sent to the engine as speech.
    #[test]
    fn a_hold_without_speech_says_it_heard_nothing() {
        use yantrik_say::capture::Keep;
        let mut u = Utterance::keeping(0.01, 800, Keep::All);
        for _ in 0..20 {
            u.push(&[0.025; 10]);
        }
        assert_eq!(finish_listening(u, Stop::Released, true).err(), Some("I heard nothing."));
        assert!(!NO_SPEECH.is_empty() && NO_SPEECH.contains("30 seconds"));
    }

    /// The sound is looked at from a thread of its own, and only when the key was seen held (round 3): this file
    /// never calls `sound_playing` on the listening thread.
    #[test]
    fn the_sound_is_looked_at_from_a_thread_of_its_own_and_only_for_a_held_key() {
        let src = include_str!("voice.rs").split("\nmod tests {").next().unwrap();
        assert_eq!(src.matches("sound_playing").count(), 1, "named once, handed to the lookout");
        assert!(!src.contains("sound_playing()"), "never called here");
        assert!(src.contains("Lookout::new(") && src.contains("held_key,"));
    }

    /// A tap, or a key the shell cannot see, listens until speech ends as before.
    #[test]
    fn a_key_that_is_not_seen_held_listens_until_speech_ends() {
        use yantrik_say::heard::Key;
        for key in [Key::Unseen, Key::Up { held_ms: 120 }] {
            let mut u = Utterance::new(0.01, 800);
            let mut frame = 0usize;
            let stop = listen_keyed(&mut u, &mut Instant::now(), || key, || {
                let level = if (3..=7).contains(&frame) { 0.12 } else { 0.025 };
                frame += 1;
                assert!(frame < 100);
                MicRead::Audio(vec![level; 10])
            });
            assert!(matches!(stop, Stop::SpeechEnd));
        }
    }

    /// The sign that it listens (state `LISTENING`) is raised after the microphone is open, not at the press; the
    /// press shows `PREPARING` (#1945).
    #[test]
    fn the_sign_that_it_listens_comes_after_the_microphone_is_open() {
        let src = include_str!("voice.rs").split("\nmod tests {").next().unwrap();
        let open = src.find("Input::open(ticket)").expect("the microphone is opened here");
        let sign = src.find("progress(ui, ticket, LISTENING, \"\")").expect("the sign is raised here");
        assert!(open < sign, "the sign must not come before the open microphone");
        assert_eq!(src.matches("progress(ui, ticket, LISTENING").count(), 1);
        assert!(src.contains("ui.set_voice_state(PREPARING);"), "the press itself shows only that it prepares");
        assert!(!src.contains("ui.set_voice_state(LISTENING)"));
    }

    /// The key works over any app, so the Lens, where the sign is, comes in front before the microphone is asked for.
    #[test]
    fn the_key_brings_the_sign_that_it_listens_in_front() {
        let src = include_str!("voice.rs").split("
mod tests {").next().unwrap();
        let press = &src[src.find("pub fn press(").unwrap()..];
        let raise = press.find("come_forward();").expect("the shell comes forward");
        assert!(press[..raise].contains("if via == yantrik_say::heard::Via::Shortcut {"));
        assert!(raise < press.find("private_mode::is_on()").unwrap(), "what is said in Private mode is seen too");
        assert!(raise < press.find("recognize(").unwrap());
    }

    #[test]
    fn capture_starts_without_waiting_for_the_model_and_checks_release() {
        let src = include_str!("voice.rs").split("
mod tests {").next().unwrap();
        let body = &src[src.find("
fn recognize(").unwrap()..];
        let load = body.find("hearing::begin(").unwrap();
        let first = body.find("if too_late() {").unwrap();
        let open = body.find("Input::open(ticket)").unwrap();
        let second = body.rfind("if too_late() {").unwrap();
        let sign = body.find("LISTENING, \"\"").unwrap();
        assert!(first < load && load < open && open < second && second < sign);
        assert!(sign < body.find("drop(input)").unwrap());
        assert!(body.find("drop(input)").unwrap() < body.find("turn.finish(").unwrap());
    }

    /// Only the shortcut's path says the key was pressed; the Lens's microphone button never does.
    #[test]
    fn only_the_shortcut_marks_a_press_as_the_key() {
        let shortcut = include_str!("voice/shortcut.rs");
        assert_eq!(shortcut.matches("super::from_shortcut(key)").count(), 1);
        let voice_mode = include_str!("wire/voice_mode.rs");
        assert!(!voice_mode.contains("from_shortcut"));
        let src = include_str!("voice.rs").split("\nmod tests {").next().unwrap();
        assert_eq!(src.matches("FROM_SHORTCUT.swap(false").count(), 1, "taken at the start of every press");
    }

    /// The release reaches the listening that began with the key down, and no other.
    #[test]
    fn a_release_ends_only_a_listening_the_key_holds() {
        use yantrik_say::heard::Key;
        set_key(Key::Unseen);
        key_released(900);
        assert!(matches!(key_now(), Key::Unseen), "a tap listens until quiet");
        set_key(Key::Down);
        key_released(900);
        assert!(matches!(key_now(), Key::Up { held_ms: 900 }));
        key_released(4000);
        assert!(matches!(key_now(), Key::Up { held_ms: 900 }), "a later press changes nothing");
        set_key(Key::Unseen);
    }

    #[test]
    fn device_loss_does_not_transcribe_partial_speech() {
        let mut u = Utterance::new(0.01, 800);
        for level in [0.02, 0.12, 0.12, 0.12] {
            u.push(&[level; 10]);
        }
        let stop = listen(&mut u, &mut Instant::now(), || MicRead::Closed);
        assert!(matches!(stop, Stop::InputClosed));
        assert!(finish_listening(u, stop, true).is_err());
    }

    #[test]
    fn recording_reaches_the_persons_send_with_only_the_recognized_text() {
        let frames = recorded_request();
        // Deterministic stand-in for the model on CI, which has no weights.
        assert!((16_000..48_000).contains(&frames.len()));
        let text = String::from("Open the Notes app.");
        let (source, delivered) = send_spoken(text, |words| (crate::turn_source::source(), words));
        assert_eq!(source, crate::turn_source::Source::Spoken);
        assert_eq!(delivered, "Open the Notes app.");
    }

    #[test]
    #[ignore = "on the Mac mini with the image's local Whisper model"]
    fn measure_recorded_request() {
        let engine = WhisperEngine::from_dir(std::path::Path::new("/opt/yantrik/models/whisper")).unwrap();
        let frames = recorded_request();
        for run in 1..=4 {
            let started = Instant::now();
            let result = engine.transcribe_with_progress(&frames, |_| true).unwrap();
            eprintln!("run {run}, {} ms, {} samples", started.elapsed().as_millis(), frames.len());
            assert!(result.text.to_lowercase().contains("notes"), "{}", result.text);
        }
    }

    #[test]
    #[ignore = "requires the image's local Whisper model"]
    fn transcribe_recorded_request_in_webcam_noise() {
        let engine = WhisperEngine::from_dir(std::path::Path::new("/opt/yantrik/models/whisper")).unwrap();
        let (frames, end_ms) = recorded_in_room(0.025, 0);
        let result = engine.transcribe_with_progress(&frames, |_| true).unwrap();
        eprintln!("end at {end_ms} ms, {} samples", frames.len());
        assert!(result.text.to_lowercase().contains("notes"), "{}", result.text);
    }

    #[test]
    fn resampling_preserves_the_first_and_last_syllables() {
        for rate in [44_100, 48_000] {
            let mut audio = vec![0.0; rate as usize];
            for (i, sample) in audio.iter_mut().enumerate() {
                if i < 2000 || i >= rate as usize - 2000 {
                    *sample = (i as f32 * 0.1).sin();
                }
            }
            let pcm = resample(&audio, rate, 16_000).unwrap();
            assert_eq!(pcm.len(), 16_000);
            assert!(pcm[..400].iter().any(|x| x.abs() > 0.5));
            assert!(pcm[15_600..].iter().any(|x| x.abs() > 0.5));
        }
    }

    #[test]
    fn old_completion_cannot_be_delivered_after_cancel() {
        let before = Ticket::current();
        disarm();
        assert!(!before.valid());
        assert_ne!(before.0, Ticket::current().0);
    }
}
