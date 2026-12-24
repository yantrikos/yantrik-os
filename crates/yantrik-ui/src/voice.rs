//! One press, one local transcription, one ordinary Lens turn (#1786).
//! Only the model is cached. The worker and input stream have no idle lifetime.

mod input;
pub mod shortcut;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use yantrik_companion::config::VoiceConfig;
use yantrik_companion::voice::mic_gate::MicRead;
use yantrik_companion::voice::{Utterance, VADEvent};
use yantrik_ml::WhisperEngine;

use crate::wire::shell_overlays::{Overlay, OverlayCoordinator};
use crate::App;
use input::Input;

// Each press belongs to the current privacy interval. A quick lock/unlock or Private
// on/off during model loading, STT or delivery must never resume an older session.
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn disarm() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

#[derive(Clone, Copy)]
struct Ticket(u64);

impl Ticket {
    fn current() -> Self {
        Self(GENERATION.load(Ordering::SeqCst))
    }

    fn valid(self) -> bool {
        !crate::session_lock::is_locked()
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

const PREPARING: i32 = 2;
const LISTENING: i32 = 0;
const TRANSCRIBING: i32 = 1;

type Model = Arc<Mutex<Option<WhisperEngine>>>;

#[derive(Default, Clone)]
pub struct Voice {
    model: Model,
    // A late completion after Cancel must not clear the next recording's UI.
    latest: Arc<AtomicU64>,
}

fn mind() -> Option<String> {
    crate::wire::harness::host().map(|host| host.active_id())
}

fn hide(ui: &App) {
    ui.set_voice_active(false);
    ui.set_voice_transcribed("".into());
}

pub fn cancel(ui: &App) {
    disarm();
    hide(ui);
}

impl Voice {
    pub fn press(&self, ui: &App, config: &VoiceConfig) {
        use slint::ComponentHandle;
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
        if crate::private_mode::is_on() {
            crate::streaming::say(&weak, None, "desktop", "Voice is off in Private mode.");
            return;
        }

        disarm();
        let ticket = Ticket::current();
        self.latest.store(ticket.0, Ordering::SeqCst);
        let latest = self.latest.clone();
        let chosen = mind();
        ui.set_voice_state(PREPARING);
        ui.set_voice_transcribed("".into());
        ui.set_voice_active(true);
        let config = config.clone();
        let model = self.model.clone();
        let worker = weak.clone();
        let started = std::thread::Builder::new().name("voice-turn".into()).spawn(move || {
            let result = recognize(&model, &config, &worker, ticket);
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
                        let sure = yantrik_say::heard::judge(yantrik_say::heard::MEASURED_BAR, heard.confidence, heard.whole);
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
    match sure {
        Some(sure) => crate::turn_source::spoken_from_press(sure, || send(text)),
        None => send_spoken(text, send),
    }
}

/// When the last press's speech ended: only a time, in process memory, like `LAST_MIC_USE`. The shell logs how long it
/// took from here to the act of a plain command (#1945).
static SPEECH_ENDED: Mutex<Option<Instant>> = Mutex::new(None);

pub(crate) fn since_speech_ended() -> Option<Duration> {
    SPEECH_ENDED.lock().ok().and_then(|at| at.map(|t| t.elapsed()))
}

/// What a press of the key came to: the words, how sure the engine is of them, and whether the speech
/// ended by itself (one whole utterance) and not by the cap, a cancel or a closed microphone.
struct Heard {
    text: String,
    confidence: Option<yantrik_say::heard::Confidence>,
    whole: bool,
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
const MODEL_MISSING: &str = "I couldn’t load the local speech model.";
const NO_SPEECH: &str = "I didn’t hear speech in 30 seconds. Try moving closer to the microphone.";

enum Stop {
    SpeechEnd,
    Cap,
    Cancel,
    InputClosed,
}

fn listen(utterance: &mut Utterance, last_voice: &mut Instant, mut read: impl FnMut() -> MicRead) -> Stop {
    loop {
        match read() {
            MicRead::Pending => std::thread::sleep(Duration::from_millis(20)),
            MicRead::Expired => return Stop::Cap,
            MicRead::Closed => return Stop::InputClosed,
            MicRead::Audio(chunk) => match utterance.push(&chunk) {
                VADEvent::Speech => *last_voice = Instant::now(),
                VADEvent::EndOfSpeech => return Stop::SpeechEnd,
                VADEvent::Silence => {}
            },
        }
    }
}

fn finish_listening(utterance: Utterance, stop: Stop, valid: bool) -> Result<Vec<f32>, &'static str> {
    // Disarming wins even when the callback saw the deadline or the last frame first.
    let stop = if valid { stop } else { Stop::Cancel };
    let reason = match stop {
        Stop::SpeechEnd => "speech end",
        Stop::Cap => "cap",
        Stop::Cancel => "cancel",
        Stop::InputClosed => "input closed",
    };
    tracing::info!(floor = utterance.noise_floor(), threshold = utterance.threshold(), reason, "Voice listening stopped");
    match stop {
        Stop::Cancel => Err(CANCELLED),
        Stop::InputClosed => Err("The microphone stopped before I heard a complete request."),
        Stop::Cap if !utterance.has_clear_speech() => Err(NO_SPEECH),
        Stop::SpeechEnd | Stop::Cap => {
            let speech = utterance.into_samples();
            if speech.is_empty() { Err(NO_SPEECH) } else { Ok(speech) }
        }
    }
}

fn recognize(
    model: &Model,
    config: &VoiceConfig,
    ui: &slint::Weak<App>,
    ticket: Ticket,
) -> Result<Heard, &'static str> {
    let mut cached = model.lock().map_err(|_| MODEL_MISSING)?;
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    if cached.is_none() {
        let dir = config.whisper_model_dir.as_deref().unwrap_or("/opt/yantrik/models/whisper");
        let start = Instant::now();
        let engine = WhisperEngine::from_dir(std::path::Path::new(dir)).map_err(|err| {
            tracing::warn!(%err, "Local voice model unavailable");
            MODEL_MISSING
        })?;
        tracing::info!(load_ms = start.elapsed().as_millis() as u64, "Voice model ready");
        *cached = Some(engine);
    }
    let stt = cached.as_ref().ok_or(MODEL_MISSING)?;
    let input = Input::open(ticket).map_err(|err| {
        tracing::warn!(%err, "Voice input unavailable");
        "Check that a microphone is connected and available."
    })?;
    LAST_MIC_USE.store(chrono::Utc::now().timestamp().max(0) as u64, Ordering::Relaxed);
    progress(ui, ticket, LISTENING, "");
    let mut utterance = Utterance::new(config.silence_threshold, config.silence_duration_ms);
    let mut last_voice = Instant::now();
    let stop = listen(&mut utterance, &mut last_voice, || {
        if ticket.valid() { input.read() } else { MicRead::Closed }
    });
    let rate = input.rate;
    drop(input);
    let whole = matches!(stop, Stop::SpeechEnd) && ticket.valid();
    if let Ok(mut at) = SPEECH_ENDED.lock() {
        *at = Some(Instant::now());
    }
    let speech = finish_listening(utterance, stop, ticket.valid())?;
    progress(ui, ticket, TRANSCRIBING, "");
    let pcm = if rate == stt.sample_rate() {
        speech
    } else {
        let samples = resample(&speech, rate, stt.sample_rate())
            .map_err(|_| "I couldn’t convert the microphone audio.")?;
        drop(speech);
        samples
    };
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    let started = Instant::now();
    let result = stt.transcribe_with_progress(&pcm, |prefix| {
        if !ticket.valid() {
            return false;
        }
        progress(ui, ticket, TRANSCRIBING, prefix);
        true
    }).map_err(|_| "I couldn’t transcribe that request.")?;
    tracing::info!(
        audio_ms = (pcm.len() as u64 * 1000) / stt.sample_rate() as u64,
        stt_ms = started.elapsed().as_millis() as u64,
        since_last_voiced_chunk_ms = last_voice.elapsed().as_millis() as u64,
        "Voice transcription timing"
    );
    if result.text.trim().is_empty() {
        return Err("I didn’t catch that.");
    }
    let confidence = Some(yantrik_say::heard::Confidence { avg_logprob: result.avg_logprob, no_speech_prob: result.no_speech_prob });
    Ok(Heard { text: result.text, confidence, whole })
}

fn resample(samples: &[f32], source_rate: u32, target_rate: u32) -> anyhow::Result<Vec<f32>> {
    use rubato::{FftFixedInOut, Resampler};
    let mut converter = FftFixedInOut::<f32>::new(
        source_rate as usize, target_rate as usize, 1024, 1,
    )?;
    let frames = samples.len() * target_rate as usize / source_rate as usize;
    let delay = converter.output_delay();
    let mut pcm = Vec::with_capacity(frames + delay);
    for block in samples.chunks(converter.input_frames_next()) {
        let output = converter.process_partial(Some(&[block]), None)?;
        pcm.extend_from_slice(&output[0]);
    }
    // Flush the filter tail. A single FFT as long as the recording used to
    // leave up to half the words in the resampler when it was dropped.
    if pcm.len() < frames + delay {
        let output = converter.process_partial::<&[f32]>(None, None)?;
        pcm.extend_from_slice(&output[0]);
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
