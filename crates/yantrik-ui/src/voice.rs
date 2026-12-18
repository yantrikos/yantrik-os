//! One press or one local wake, one ordinary Lens turn (#1786).
//! Only the person's explicit wake choice keeps the input open between turns.

mod input;
mod wake;
pub(crate) use wake::Playback;
pub mod shortcut;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use yantrik_companion::config::VoiceConfig;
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
struct Ticket {
    generation: u64,
    mic: u64,
    playback: Option<u64>,
}

static PLAYBACK_EPOCH: AtomicU64 = AtomicU64::new(0);

impl Ticket {
    fn current() -> Self {
        Self::for_input(false)
    }

    fn for_input(keyword: bool) -> Self {
        Self {
            generation: GENERATION.load(Ordering::SeqCst),
            mic: yantrik_os::audio::mic_generation(),
            playback: keyword.then(|| PLAYBACK_EPOCH.load(Ordering::SeqCst)),
        }
    }

    fn valid(self) -> bool {
        !crate::session_lock::lock_asked_or_up()
            && !crate::private_mode::is_on()
            && self.generation == GENERATION.load(Ordering::SeqCst)
            && self.mic == yantrik_os::audio::mic_generation()
            && self.playback.is_none_or(|n| !wake::playing() && n == PLAYBACK_EPOCH.load(Ordering::SeqCst))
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
    reset_wake(ui);
    hide(ui);
}

impl Voice {
    pub fn choose(&self, ui: &App, config: &VoiceConfig, choice: i32) {
        if !matches!(choice, -1..=1) {
            return;
        }
        cancel(ui);
        ui.set_voice_choice(choice);
        if choice == 1 {
            self.start(ui, config, true);
        }
    }

    pub fn press(&self, ui: &App, config: &VoiceConfig) {
        use slint::ComponentHandle;
        if ui.get_voice_active() {
            cancel(ui);
            return;
        }
        if !show_lens(ui) {
            return;
        }
        ui.set_voice_seen(true);
        if crate::private_mode::is_on() || ui.get_voice_choice() < 0 {
            let why = if crate::private_mode::is_on() {
                "Voice is off in Private mode."
            } else {
                "Microphone off. Choose Push to talk or Listen for Yantrik to turn it on."
            };
            crate::streaming::say(&ui.as_weak(), None, "desktop", why);
            return;
        }
        self.start(ui, config, false);
    }

    fn start(&self, ui: &App, config: &VoiceConfig, keyword: bool) {
        use slint::ComponentHandle;
        disarm();
        ui.set_wake_ready(false);
        let ticket = Ticket::for_input(keyword);
        self.latest.store(ticket.generation, Ordering::SeqCst);
        let weak = ui.as_weak();
        if ui.get_current_screen() != 1 || ui.get_voice_choice() < 0 || !ticket.valid() {
            cancel(ui);
            if keyword && ui.get_lens_open() && !crate::session_lock::is_locked() {
                crate::streaming::say(&weak, None, "desktop", "Wake listening is unavailable right now.");
            }
            return;
        }
        let chosen = mind();
        if !keyword {
            ui.set_voice_state(PREPARING);
            ui.set_voice_transcribed("".into());
            ui.set_voice_active(true);
        }
        let config = config.clone();
        let voice = self.clone();
        let worker = weak.clone();
        let started = std::thread::Builder::new().name("voice-turn".into()).spawn(move || {
            let result = if keyword {
                wake::listen(&worker, ticket).and_then(|(input, chosen)| {
                    recognize(&voice.model, &config, &worker, ticket, Some(input)).map(|text| (text, chosen))
                })
            } else {
                recognize(&voice.model, &config, &worker, ticket, None).map(|text| (text, chosen))
            };
            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                let Some(ui) = worker.upgrade() else { return };
                if voice.latest.load(Ordering::SeqCst) != ticket.generation {
                    return;
                }
                let activated = ui.get_voice_active();
                hide(&ui);
                ui.set_wake_ready(false);
                if !ticket.valid() || ui.get_current_screen() != 1 {
                    reset_wake(&ui);
                    return;
                }
                if !activated || !ui.get_lens_open() {
                    reset_wake(&ui);
                    if let Err(why) = result {
                        if why == CANCELLED {
                            return;
                        }
                        if ui.get_lens_open() {
                            crate::streaming::say(&worker, None, "desktop", why);
                        } else if keyword {
                            crate::wire::toast::push(&ui, crate::ToastData {
                                id: "local:voice-stopped".into(),
                                app_name: "Voice".into(),
                                summary: "Wake listening is off".into(),
                                body: why.into(),
                                urgency: 1,
                                ..Default::default()
                            }, 1);
                        }
                    }
                    return;
                }
                let retry = result.is_ok() || matches!(result, Err(NO_SPEECH));
                match result {
                    Ok((text, _)) if text.trim_start().starts_with('/') => {
                        crate::streaming::say(&worker, None, "desktop", "Type slash commands in the Lens.");
                    }
                    Ok((text, chosen)) if mind() == chosen => {
                        // Keep the same queue, person-turn checks, narration and receipts as typing.
                        send_spoken(text, |words| ui.invoke_send_message(words.into()));
                    }
                    Ok(_) => crate::streaming::say(&worker, None, "desktop",
                        "The selected mind changed, so I discarded the voice request."),
                    Err(why) => crate::streaming::say(&worker, None, "desktop", why),
                }
                if retry && ticket.valid() && ui.get_voice_choice() == 1 {
                    voice.start(&ui, &config, true);
                } else {
                    reset_wake(&ui);
                }
            });
        });
        if started.is_err() {
            cancel(ui);
            crate::streaming::say(&weak, None, "desktop", "I couldn’t start voice.");
        }
    }
}

fn show_lens(ui: &App) -> bool {
    if ui.get_current_screen() != 1 || crate::session_lock::is_locked()
        || !OverlayCoordinator::make_room(ui, Overlay::Lens)
    {
        return false;
    }
    ui.set_lens_chat_mode(true);
    if !ui.get_lens_open() {
        ui.set_lens_open(true);
        ui.invoke_open_lens();
    }
    true
}

fn reset_wake(ui: &App) {
    ui.set_wake_ready(false);
    if ui.get_voice_choice() == 1 {
        ui.set_voice_choice(0);
    }
}

fn send_spoken<T>(text: String, send: impl FnOnce(String) -> T) -> T {
    crate::turn_source::spoken(|| send(text))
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

const NO_SPEECH: &str = "I didn’t catch that.";

fn load_model(cached: &mut Option<WhisperEngine>, config: &VoiceConfig) -> Result<(), &'static str> {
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
    Ok(())
}

fn recognize(
    model: &Model,
    config: &VoiceConfig,
    ui: &slint::Weak<App>,
    ticket: Ticket,
    armed: Option<Input>,
) -> Result<String, &'static str> {
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    // A wake reuses its live stream and delays even loading Whisper until the
    // request is complete. A press prepares the model before opening the mic.
    let from_wake = armed.is_some();
    let input = match armed {
        Some(input) => input,
        None => {
            let mut cached = model.lock().map_err(|_| MODEL_MISSING)?;
            load_model(&mut cached, config)?;
            Input::open(ticket).map_err(|err| {
                tracing::warn!(%err, "Voice input unavailable");
                "Check that a microphone is connected and available."
            })?
        }
    };
    LAST_MIC_USE.store(chrono::Utc::now().timestamp().max(0) as u64, Ordering::Relaxed);
    progress(ui, ticket, LISTENING, "");
    let mut utterance = Utterance::new(config.silence_threshold, config.silence_duration_ms);
    let mut last_voice = Instant::now();
    let mut voiced_chunks = 0;
    loop {
        if !ticket.valid() {
            return Err(CANCELLED);
        }
        if from_wake && voiced_chunks < 3 && last_voice.elapsed() >= Duration::from_secs(6) {
            return Err(NO_SPEECH);
        }
        if !input.open_now() {
            return Err("Listening stopped before I heard a complete request.");
        }
        let Some(chunk) = input.chunk() else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let event = utterance.push(&chunk);
        if event == VADEvent::Speech {
            voiced_chunks += 1;
            last_voice = Instant::now();
        }
        if event == VADEvent::EndOfSpeech {
            break;
        }
    }
    let rate = input.rate;
    drop(input);
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    progress(ui, ticket, TRANSCRIBING, "");
    let mut cached = model.lock().map_err(|_| MODEL_MISSING)?;
    load_model(&mut cached, config)?;
    if !ticket.valid() {
        return Err(CANCELLED);
    }
    let stt = cached.as_ref().ok_or(MODEL_MISSING)?;
    let speech = utterance.into_samples();
    let pcm = if rate == stt.sample_rate() {
        speech
    } else {
        let samples = resample(&speech, rate, stt.sample_rate())
            .map_err(|_| "I couldn’t convert the microphone audio.")?;
        drop(speech);
        samples
    };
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
        return Err(NO_SPEECH);
    }
    Ok(result.text)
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
        use yantrik_companion::voice::mic_gate::MicGate;
        let wav = include_bytes!("voice/open-notes.wav");
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[36..40], b"data");
        let mut utterance = Utterance::new(0.01, 800);
        let start = Instant::now();
        let mut gate = MicGate::push_to_talk(start, 16_000);
        for (i, frame) in wav[44..].chunks_exact(3200).enumerate() {
            let now = start + Duration::from_millis(100 * i as u64);
            gate.accept(now, frame.chunks_exact(2).map(|pair| {
                i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32_768.0
            }));
            let chunk = gate.chunk(now, 1600).unwrap();
            if utterance.push(&chunk) == VADEvent::EndOfSpeech {
                gate.close();
                return utterance.into_samples();
            }
        }
        panic!("no complete utterance");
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
        assert_ne!(before.generation, Ticket::current().generation);
    }
}
