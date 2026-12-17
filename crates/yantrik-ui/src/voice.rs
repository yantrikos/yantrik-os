//! Voice Runtime — persistent, always-available voice interaction engine.
//!
//! Replaces the old session-based VoiceSession with a continuous runtime that:
//! - Responds to push-to-talk activation (Super+Space)
//! - Supports conversational follow mode (15s window after each exchange)
//! - Implements barge-in (instant TTS stop when user speaks during playback)
//! - Streams LLM response → sentence-split → TTS for low latency
//! - Injects OS context (active app, selection, etc.) into each turn
//!
//! All processing is local — Whisper STT on CPU and the image's own Piper voice. No internet required.
//!
//! A spoken request is the person's turn to the chosen mind (#1786): the transcript goes through
//! the Lens's own send (`wire/chat.rs` `dispatch`) marked `turn_source::spoken`, so Talk 1,
//! cards and receipts work by voice as by typing. Minds get the text only. The microphone stream
//! is paused and its samples dropped unless push-to-talk or follow mode has it open; nothing is
//! written to disk. The pure rules (gate, pipeline, plain-reply test) are `yantrik_companion::spoken`.
//!
//! LAZY INITIALIZATION: Models (Whisper, TTS) and audio devices are only loaded
//! on first activation, not at boot. This avoids blocking the UI during startup
//! and gracefully handles VMs without audio hardware.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering};
use yantrik_companion::spoken::{plain_reply_for_speech, Unavailable};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use yantrik_companion::config::VoiceConfig;
use yantrik_companion::voice::{voice_profile_for_bond, SimpleVAD, VADEvent};
use yantrik_ml::{TTSEngine, WhisperEngine};

use crate::bridge::CompanionBridge;
use crate::App;

// ─── Reply hand-back and the microphone record ──────────────────────────────

/// Where the Lens hands the finished reply of a turn the person said aloud (one-shot).
static REPLY_WANTED: Mutex<Option<crossbeam_channel::Sender<String>>> = Mutex::new(None);
/// Whether the microphone was opened on this machine today (day number); the audio itself is never recorded.
static MIC_USED_DAY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn today_number() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400 + 1)
}

/// Whether the microphone was used today, for "What left this machine" (it says: locally only).
pub fn mic_used_today() -> bool {
    MIC_USED_DAY.load(Ordering::Relaxed) == today_number()
}

/// Called by the Lens when a reply finishes: if the person spoke this turn, the voice runtime gets the words.
pub fn offer_reply(text: &str) {
    if let Ok(mut slot) = REPLY_WANTED.lock() {
        if let Some(tx) = slot.take() {
            let _ = tx.send(text.to_string());
        }
    }
}

// ─── Voice mode state machine ───────────────────────────────────────────────

/// Voice runtime mode.
/// Stored as AtomicU8 for lock-free thread sharing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum VoiceMode {
    /// Not listening. Waiting for push-to-talk activation.
    Idle = 0,
    /// Microphone active, capturing speech via VAD.
    Listening = 1,
    /// Speech captured, running STT + LLM processing.
    Processing = 2,
    /// Playing TTS response. Monitoring mic for barge-in.
    Speaking = 3,
    /// Follow mode — listening for 15s without requiring hotkey.
    Following = 4,
}

impl VoiceMode {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Idle,
            1 => Self::Listening,
            2 => Self::Processing,
            3 => Self::Speaking,
            4 => Self::Following,
            _ => Self::Idle,
        }
    }

    /// Map to Slint voice-state property (0=listening, 1=transcribing, 2=speaking).
    fn to_ui_state(self) -> i32 {
        match self {
            Self::Idle => -1,       // hidden
            Self::Listening => 0,   // listening
            Self::Processing => 1,  // transcribing
            Self::Speaking => 2,    // speaking
            Self::Following => 0,   // listening (follow mode)
        }
    }
}

// ─── Shared state ───────────────────────────────────────────────────────────

/// Thread-safe shared state between VoiceRuntime, UI thread, and hotkey handler.
pub struct VoiceState {
    /// Current mode (AtomicU8 for lock-free access).
    mode: AtomicU8,
    /// Signal to activate listening (set by hotkey handler, cleared by runtime).
    activate: AtomicBool,
    /// Voice was asked for and has neither reached a mode nor failed: the runtime is loading
    /// models and the mic, and the mode stays Idle meanwhile. Set by `activate`; cleared by any
    /// `set_mode` and by `finish_starting` (#1615).
    starting: AtomicBool,
    /// Signal to stop TTS immediately (barge-in).
    stop_tts: AtomicBool,
    /// Signal to shut down the runtime.
    shutdown: AtomicBool,
    /// Conversation turn count (for follow mode context).
    turn_count: AtomicI32,
    /// OS context snapshot for the next voice turn.
    context_snapshot: Mutex<String>,
}

impl VoiceState {
    fn new() -> Self {
        Self {
            mode: AtomicU8::new(VoiceMode::Idle as u8),
            activate: AtomicBool::new(false),
            starting: AtomicBool::new(false),
            stop_tts: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            turn_count: AtomicI32::new(0),
            context_snapshot: Mutex::new(String::new()),
        }
    }

    pub fn mode(&self) -> VoiceMode {
        VoiceMode::from_u8(self.mode.load(Ordering::Relaxed))
    }

    fn set_mode(&self, mode: VoiceMode) {
        self.mode.store(mode as u8, Ordering::Relaxed);
        self.starting.store(false, Ordering::Relaxed);
    }

    /// Whether an activation was asked for and has neither reached a mode nor failed.
    /// A runtime that was shut down (Cancel) will never finish starting, so it is not starting.
    pub fn starting(&self) -> bool {
        self.starting.load(Ordering::Relaxed) && !self.is_shutdown()
    }

    /// The activation ended without reaching a mode (the audio could not start).
    fn finish_starting(&self) {
        self.starting.store(false, Ordering::Relaxed);
    }

    /// Called by the hotkey handler (Super+Space) to start listening.
    pub fn activate(&self) {
        self.starting.store(true, Ordering::Relaxed);
        self.activate.store(true, Ordering::Relaxed);
    }

    /// Check and clear the activation signal.
    fn take_activate(&self) -> bool {
        self.activate.swap(false, Ordering::Relaxed)
    }

    /// Signal barge-in — stop TTS immediately.
    fn request_stop_tts(&self) {
        self.stop_tts.store(true, Ordering::Relaxed);
    }

    /// Check and clear the stop-TTS signal.
    fn take_stop_tts(&self) -> bool {
        self.stop_tts.swap(false, Ordering::Relaxed)
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }

    pub fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Relaxed)
    }

    /// Set the OS context snapshot for the next voice turn.
    pub fn set_context(&self, ctx: String) {
        if let Ok(mut c) = self.context_snapshot.lock() {
            *c = ctx;
        }
    }

    /// Take the current context snapshot (clears it).
    fn take_context(&self) -> String {
        self.context_snapshot
            .lock()
            .ok()
            .map(|mut c| std::mem::take(&mut *c))
            .unwrap_or_default()
    }
}

// ─── Voice Runtime ──────────────────────────────────────────────────────────

/// The persistent voice runtime. Created once at startup, lives for the entire session.
pub struct VoiceRuntime {
    pub state: Arc<VoiceState>,
    handle: Option<JoinHandle<()>>,
}

impl VoiceRuntime {
    /// Start the voice runtime on a background thread.
    /// Returns immediately — the runtime runs until shutdown() is called.
    ///
    /// LAZY: Models and audio devices are NOT loaded until first activation.
    /// The thread just sleeps in idle mode, consuming zero CPU.
    pub fn start(
        bridge: Arc<CompanionBridge>,
        ui_weak: slint::Weak<App>,
        voice_config: VoiceConfig,
    ) -> Self {
        let state = Arc::new(VoiceState::new());
        let state_clone = state.clone();

        let handle = std::thread::Builder::new()
            .name("voice-runtime".into())
            .spawn(move || {
                // However the runtime ends (a return or a panic), voice is off and nothing is starting.
                struct Off(Arc<VoiceState>);
                impl Drop for Off {
                    fn drop(&mut self) {
                        self.0.set_mode(VoiceMode::Idle);
                    }
                }
                let _off = Off(state_clone.clone());
                if let Err(e) = voice_runtime_loop(bridge, ui_weak, voice_config, state_clone) {
                    tracing::error!("Voice runtime error: {e}");
                }
            })
            .expect("failed to spawn voice runtime thread");

        tracing::info!("Voice runtime started (lazy — models load on first activation)");
        Self {
            state,
            handle: Some(handle),
        }
    }

    /// Shut down the voice runtime and wait for the thread to finish.
    pub fn stop(&mut self) {
        self.state.shutdown();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VoiceRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

// ─── Follow mode config ─────────────────────────────────────────────────────

const FOLLOW_MODE_DURATION: Duration = Duration::from_secs(15);
const BARGE_IN_ENERGY_THRESHOLD: f32 = 0.015;

// ─── Lazy-loaded audio pipeline ─────────────────────────────────────────────

/// TTS backend — tries Piper neural first, falls back to system TTS.
enum SmartTTS {
    Piper(yantrik_ml::PiperTTS),
    System(TTSEngine),
}

impl AudioPipeline {
    fn open_mic(&self) {
        if !self.capturing.swap(true, Ordering::SeqCst) {
            MIC_USED_DAY.store(today_number(), Ordering::Relaxed);
            let _ = self._input_stream.play();
        }
    }

    /// Shut: the stream pauses, the callback drops anything still arriving, and the buffer is emptied.
    fn close_mic(&self) {
        if self.capturing.swap(false, Ordering::SeqCst) {
            let _ = self._input_stream.pause();
            if let Ok(mut buf) = self.audio_buffer.lock() {
                buf.clear();
            }
        }
    }
}

impl SmartTTS {
    fn speak(&self, text: &str, params: Option<&yantrik_ml::VoiceParams>) -> anyhow::Result<()> {
        match self {
            SmartTTS::Piper(p) => p.speak(text, params),
            SmartTTS::System(s) => s.speak(text, params),
        }
    }

    fn is_speaking(&self) -> bool {
        match self {
            SmartTTS::Piper(p) => p.is_speaking(),
            SmartTTS::System(s) => s.is_speaking(),
        }
    }
}

/// All the heavy resources that are loaded lazily on first voice activation.
struct AudioPipeline {
    stt: WhisperEngine,
    tts: SmartTTS,
    audio_buffer: Arc<Mutex<Vec<f32>>>,
    #[allow(dead_code)]
    mic_energy: Arc<Mutex<f32>>,
    _input_stream: cpal::Stream, // kept alive via ownership
    /// Samples are kept only while this is true; the stream is paused with it.
    capturing: Arc<AtomicBool>,
    mic_sample_rate: u32,
    whisper_sample_rate: u32,
    chunk_samples: usize,
}

/// Try to initialize the audio pipeline. Returns None if audio hardware is unavailable.
fn init_audio_pipeline(voice_config: &VoiceConfig) -> anyhow::Result<AudioPipeline> {
    // Load Whisper STT
    tracing::info!("Voice: loading STT engine...");
    // No model, no hearing: said in one sentence in the Lens, never fetched from the internet at the
    // moment of speaking. A machine with a model directory uses only that.
    let stt = match voice_config.whisper_model_dir {
        Some(ref dir) => {
            tracing::info!(dir, "Voice: loading Whisper from directory");
            WhisperEngine::from_dir(std::path::Path::new(dir))
        }
        None => {
            tracing::info!(model = voice_config.whisper_model, "Voice: loading Whisper from Hub");
            WhisperEngine::from_hub(&voice_config.whisper_model)
        }
    }
    .map_err(|e| {
        tracing::error!("Voice: speech model unavailable: {e:#}");
        anyhow::anyhow!(Unavailable::NoModel.sentence())
    })?;

    // Load TTS — try Piper (neural) first, fall back to system TTS
    tracing::info!("Voice: loading TTS engine...");
    let tts = {
        let tts_dir = std::path::Path::new("/opt/yantrik/models/tts");
        match yantrik_ml::PiperTTS::from_dir(tts_dir) {
            Ok(piper) => {
                tracing::info!("Voice: using Piper neural TTS");
                SmartTTS::Piper(piper)
            }
            Err(e) => {
                tracing::info!(err = %e, "Voice: Piper not available, using system TTS");
                SmartTTS::System(TTSEngine::new()?)
            }
        }
    };

    // Set up microphone
    let host = cpal::default_host();
    let no_mic = |why: String| {
        tracing::error!("Voice: microphone unavailable: {why}");
        anyhow::anyhow!(Unavailable::NoMicrophone.sentence())
    };
    let input_device = host.default_input_device().ok_or_else(|| no_mic("no input device".into()))?;

    let input_config = input_device.default_input_config().map_err(|e| no_mic(e.to_string()))?;
    let mic_sample_rate = input_config.sample_rate().0;
    let mic_channels = input_config.channels() as usize;
    tracing::info!(sample_rate = mic_sample_rate, channels = mic_channels, "Voice: mic configured");

    let audio_buffer: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let buffer_clone = audio_buffer.clone();

    let mic_energy: Arc<Mutex<f32>> = Arc::new(Mutex::new(0.0));
    let energy_clone = mic_energy.clone();
    let capturing = Arc::new(AtomicBool::new(false));
    let capturing_cb = capturing.clone();

    let stream_config = cpal::StreamConfig {
        channels: input_config.channels(),
        sample_rate: input_config.sample_rate(),
        buffer_size: cpal::BufferSize::Default,
    };

    let input_stream = input_device.build_input_stream(
        &stream_config,
        move |data: &[f32], _: &cpal::InputCallbackInfo| {
            // Shut means unseen: not even the level is read.
            if !capturing_cb.load(Ordering::SeqCst) {
                return;
            }
            let mono: Vec<f32> = if mic_channels > 1 {
                data.chunks(mic_channels)
                    .map(|frame| frame.iter().sum::<f32>() / mic_channels as f32)
                    .collect()
            } else {
                data.to_vec()
            };

            if !mono.is_empty() {
                let rms = (mono.iter().map(|s| s * s).sum::<f32>() / mono.len() as f32).sqrt();
                if let Ok(mut e) = energy_clone.lock() {
                    *e = rms;
                }
            }

            if let Ok(mut buf) = buffer_clone.lock() {
                buf.extend_from_slice(&mono);
            }
        },
        |err| {
            tracing::error!("Microphone error: {err}");
        },
        None,
    )
    .map_err(|e| no_mic(e.to_string()))?;

    // Built shut: nothing is heard until push-to-talk (or follow mode) opens it.
    let _ = input_stream.pause();

    let chunk_duration_ms: u64 = 100;
    let chunk_samples = (mic_sample_rate as u64 * chunk_duration_ms / 1000) as usize;
    let whisper_sample_rate = stt.sample_rate();

    tracing::info!("Voice: audio pipeline initialized");

    Ok(AudioPipeline {
        stt,
        tts,
        audio_buffer,
        mic_energy,
        _input_stream: input_stream,
        capturing,
        mic_sample_rate,
        whisper_sample_rate,
        chunk_samples,
    })
}

// ─── The main runtime loop ──────────────────────────────────────────────────

fn voice_runtime_loop(
    bridge: Arc<CompanionBridge>,
    ui_weak: slint::Weak<App>,
    voice_config: VoiceConfig,
    state: Arc<VoiceState>,
) -> anyhow::Result<()> {
    // ── LAZY: Don't load anything at boot. Just wait for activation. ──
    let mut pipeline: Option<AudioPipeline> = None;
    let mut vad: Option<SimpleVAD> = None;
    let mut speech_buffer: Vec<f32> = Vec::new();
    let mut conversation_history: Vec<(String, String)> = Vec::new();
    let mut follow_mode_deadline: Option<Instant> = None;
    let mut init_failed = false; // Don't retry if audio init already failed

    tracing::info!("Voice runtime: idle (waiting for activation)");

    let chunk_duration_ms: u64 = 100;

    // ── Main loop ──
    while !state.is_shutdown() {
        let current_mode = state.mode();

        // ── Check for activation signal ──
        if state.take_activate() {
            match current_mode {
                VoiceMode::Idle => {
                    // ── LAZY INIT: Load models + mic on first activation ──
                    if pipeline.is_none() && !init_failed {
                        tracing::info!("Voice: first activation — initializing audio pipeline...");
                        match init_audio_pipeline(&voice_config) {
                            Ok(p) => {
                                vad = Some(SimpleVAD::new(
                                    voice_config.silence_threshold,
                                    voice_config.silence_duration_ms,
                                    chunk_duration_ms,
                                    300,
                                ));
                                pipeline = Some(p);
                                tracing::info!("Voice: audio pipeline ready");
                            }
                            Err(e) => {
                                tracing::error!("Voice: audio init failed: {e}");
                                tracing::error!("Voice: voice interaction unavailable (no audio hardware?)");
                                init_failed = true;
                                // Said in the Lens in one sentence; never a silent failure (#1786).
                                let weak = ui_weak.clone();
                                let err_msg = e.to_string();
                                let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                                    if let Some(ui) = weak.upgrade() {
                                        ui.set_voice_active(false);
                                    }
                                    crate::streaming::say(&weak, None, "desktop", &err_msg);
                                });
                                state.finish_starting();
                                continue;
                            }
                        }
                    }

                    if pipeline.is_none() {
                        // Audio already failed once this session: nothing is starting.
                        state.finish_starting();
                    }
                    if pipeline.is_some() {
                        state.set_mode(VoiceMode::Listening);
                        set_voice_ui(&ui_weak, VoiceMode::Listening, "", "");
                        // Push-to-talk: open the microphone, with nothing stale in the buffer.
                        if let Some(ref p) = pipeline {
                            if let Ok(mut buf) = p.audio_buffer.lock() {
                                buf.clear();
                            }
                            p.open_mic();
                        }
                        if let Some(ref mut v) = vad {
                            v.reset();
                        }
                        speech_buffer.clear();
                        tracing::info!("Voice: activated → listening");
                    }
                }
                VoiceMode::Speaking => {
                    state.request_stop_tts();
                }
                _ => {}
            }
        }

        // ── Mode-specific logic ──
        match current_mode {
            VoiceMode::Idle => {
                // Idle means the microphone is shut.
                if let Some(ref p) = pipeline {
                    p.close_mic();
                }
                // Check if we should enter follow mode
                if let Some(deadline) = follow_mode_deadline {
                    if Instant::now() < deadline {
                        if let Some(ref p) = pipeline {
                            p.open_mic();
                        }
                        state.set_mode(VoiceMode::Following);
                        set_voice_ui(&ui_weak, VoiceMode::Following, "", "");
                        continue;
                    } else {
                        follow_mode_deadline = None;
                    }
                }
                // Sleep longer when idle — near-zero CPU usage
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }

            VoiceMode::Listening | VoiceMode::Following => {
                let p = match pipeline.as_ref() {
                    Some(p) => p,
                    None => {
                        state.set_mode(VoiceMode::Idle);
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                let v = match vad.as_mut() {
                    Some(v) => v,
                    None => {
                        state.set_mode(VoiceMode::Idle);
                        continue;
                    }
                };

                // Check follow mode timeout
                if current_mode == VoiceMode::Following {
                    if let Some(deadline) = follow_mode_deadline {
                        if Instant::now() >= deadline {
                            state.set_mode(VoiceMode::Idle);
                            follow_mode_deadline = None;
                            set_voice_ui_hidden(&ui_weak);
                            conversation_history.clear();
                            tracing::info!("Voice: follow mode expired → idle");
                            continue;
                        }
                    }
                }

                std::thread::sleep(Duration::from_millis(chunk_duration_ms));

                // Drain audio buffer
                let chunk: Vec<f32> = {
                    let mut buf = p.audio_buffer.lock().unwrap();
                    if buf.len() < p.chunk_samples {
                        continue;
                    }
                    buf.drain(..p.chunk_samples).collect()
                };

                let event = v.process_chunk(&chunk);

                match event {
                    VADEvent::Speech | VADEvent::Silence => {
                        if v.is_in_speech() {
                            speech_buffer.extend_from_slice(&chunk);
                            if current_mode == VoiceMode::Following {
                                follow_mode_deadline = Some(Instant::now() + FOLLOW_MODE_DURATION);
                            }
                        }
                    }
                    VADEvent::EndOfSpeech => {
                        speech_buffer.extend_from_slice(&chunk);

                        if speech_buffer.is_empty() {
                            continue;
                        }

                        // ── Transition to Processing ──
                        state.set_mode(VoiceMode::Processing);
                        set_voice_ui(&ui_weak, VoiceMode::Processing, "", "");

                        // Resample to 16kHz if needed
                        let pcm_16k = if p.mic_sample_rate != p.whisper_sample_rate {
                            resample(&speech_buffer, p.mic_sample_rate, p.whisper_sample_rate)
                        } else {
                            speech_buffer.clone()
                        };
                        speech_buffer.clear();

                        // ── STT ──
                        let text = match p.stt.transcribe(&pcm_16k) {
                            Ok(result) => {
                                let t = result.text.trim().to_string();
                                if t.is_empty() {
                                    let next = if follow_mode_deadline.is_some() {
                                        VoiceMode::Following
                                    } else {
                                        VoiceMode::Idle
                                    };
                                    state.set_mode(next);
                                    if next == VoiceMode::Idle {
                                        set_voice_ui_hidden(&ui_weak);
                                    } else {
                                        set_voice_ui(&ui_weak, next, "", "");
                                    }
                                    continue;
                                }
                                t
                            }
                            Err(e) => {
                                tracing::warn!("STT error: {e}");
                                state.set_mode(VoiceMode::Idle);
                                set_voice_ui_hidden(&ui_weak);
                                continue;
                            }
                        };

                        tracing::info!(text = %text, "Voice: transcribed");
                        set_voice_ui(&ui_weak, VoiceMode::Processing, &text, "");

                        // ── The person's turn, to the chosen mind (#1786) ──
                        // The transcript goes through the Lens's own send, marked as the person's own
                        // spoken words: same road as typed text (`wire/chat.rs` dispatch), so whichever
                        // mind is chosen answers it, Talk 1 works, and the Lens shows the transcript as
                        // the person's message. The mind gets this text and never any audio.
                        let _ = state.take_context();
                        let (reply_tx, reply_rx) = crossbeam_channel::bounded::<String>(1);
                        if let Ok(mut slot) = REPLY_WANTED.lock() {
                            *slot = Some(reply_tx);
                        }
                        {
                            let weak = ui_weak.clone();
                            let said = text.clone();
                            let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
                                if let Some(ui) = weak.upgrade() {
                                    crate::turn_source::spoken(|| ui.invoke_send_message(said.into()));
                                }
                            });
                        }
                        // The turn's own narration shows in the Lens; here we only wait for the finished
                        // words, which are spoken only when short and plain.
                        let mut response_text = String::new();
                        let mut barged_in = false;
                        let waited = Instant::now();
                        let reply = loop {
                            if state.is_shutdown() || state.take_stop_tts() {
                                barged_in = true;
                                break None;
                            }
                            match reply_rx.recv_timeout(Duration::from_millis(50)) {
                                Ok(r) => break Some(r),
                                Err(crossbeam_channel::RecvTimeoutError::Timeout) if waited.elapsed() < Duration::from_secs(180) => continue,
                                Err(_) => break None,
                            }
                        };
                        if let Ok(mut slot) = REPLY_WANTED.lock() {
                            slot.take();
                        }
                        if let Some(words) = reply.as_deref().and_then(plain_reply_for_speech) {
                            let bond_level = bridge
                                .request_bond_level()
                                .recv_timeout(Duration::from_secs(2))
                                .unwrap_or(yantrik_companion::bond::BondLevel::Stranger);
                            let params = voice_profile_for_bond(&bond_level).to_voice_params();
                            state.set_mode(VoiceMode::Speaking);
                            set_voice_ui(&ui_weak, VoiceMode::Speaking, &text, &words);
                            if let Err(e) = p.tts.speak(&words, Some(&params)) {
                                tracing::warn!("TTS failed: {e}");
                            }
                            response_text = words;
                        }

                        // ── Update conversation history ──
                        if !response_text.is_empty() {
                            conversation_history.push((text.clone(), response_text.clone()));
                            if conversation_history.len() > 5 {
                                conversation_history.remove(0);
                            }
                            state.turn_count.fetch_add(1, Ordering::Relaxed);
                        }

                        // Update final UI
                        set_voice_ui(&ui_weak, VoiceMode::Speaking, &text, &response_text);

                        // ── Enter follow mode ──
                        follow_mode_deadline = Some(Instant::now() + FOLLOW_MODE_DURATION);
                        state.set_mode(VoiceMode::Following);
                        set_voice_ui(&ui_weak, VoiceMode::Following, &text, &response_text);
                        if let Some(ref mut v2) = vad {
                            v2.reset();
                        }

                        // Clear audio buffer
                        if let Ok(mut buf) = p.audio_buffer.lock() {
                            buf.clear();
                        }

                        if barged_in {
                            tracing::info!("Voice: barged in → listening for interruption");
                        } else {
                            tracing::info!("Voice: response complete → follow mode (15s)");
                        }
                    }
                }
            }

            VoiceMode::Processing | VoiceMode::Speaking => {
                // Handled inline above
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    tracing::info!("Voice runtime: shut down");
    Ok(())
}

// ─── Barge-in detection ─────────────────────────────────────────────────────

#[allow(dead_code)]
fn check_barge_in(mic_energy: &Arc<Mutex<f32>>) -> bool {
    mic_energy
        .lock()
        .ok()
        .map(|e| *e > BARGE_IN_ENERGY_THRESHOLD)
        .unwrap_or(false)
}

// ─── Sentence splitting ─────────────────────────────────────────────────────

#[allow(dead_code)]
fn find_sentence_break(text: &str) -> Option<usize> {
    for (i, ch) in text.char_indices() {
        if matches!(ch, '.' | '!' | '?' | '\n') {
            let pos = i + ch.len_utf8();
            if text[..i].trim().len() > 2 {
                return Some(pos);
            }
        }
    }
    None
}

// ─── Context building ───────────────────────────────────────────────────────

#[allow(dead_code)]
fn build_conversation_context(history: &[(String, String)]) -> String {
    if history.is_empty() {
        return String::new();
    }

    let mut ctx = String::from("Recent conversation:\n");
    for (user_msg, ai_msg) in history.iter().rev().take(3).rev() {
        ctx.push_str(&format!("User: {user_msg}\nAssistant: {ai_msg}\n"));
    }
    ctx
}

#[allow(dead_code)]
fn build_voice_message(user_text: &str, os_context: &str, conv_context: &str) -> String {
    let mut msg = String::new();

    msg.push_str("[Voice interaction — respond concisely and conversationally. ");
    msg.push_str("Keep responses short (1-3 sentences) unless the user asks for detail.]\n\n");

    if !os_context.is_empty() {
        msg.push_str("[Current OS context:\n");
        msg.push_str(os_context);
        msg.push_str("]\n\n");
    }

    if !conv_context.is_empty() {
        msg.push_str("[");
        msg.push_str(conv_context);
        msg.push_str("]\n\n");
    }

    msg.push_str(user_text);
    msg
}

// ─── UI updates ─────────────────────────────────────────────────────────────

fn set_voice_ui(
    ui_weak: &slint::Weak<App>,
    mode: VoiceMode,
    transcribed: &str,
    response: &str,
) {
    let state = mode.to_ui_state();
    let transcribed = transcribed.to_string();
    let response = response.to_string();
    let weak = ui_weak.clone();
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_voice_active(state >= 0);
            ui.set_voice_state(state.max(0));
            ui.set_voice_transcribed(transcribed.into());
            ui.set_voice_response(response.into());
        }
    });
}

fn set_voice_ui_hidden(ui_weak: &slint::Weak<App>) {
    let weak = ui_weak.clone();
    let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_voice_active(false);
            ui.set_voice_state(0);
        }
    });
}

// ─── Audio resampling ───────────────────────────────────────────────────────

fn resample(samples: &[f32], source_rate: u32, target_rate: u32) -> Vec<f32> {
    if source_rate == target_rate || samples.is_empty() {
        return samples.to_vec();
    }

    use rubato::{FftFixedIn, Resampler};

    let mut resampler = FftFixedIn::<f32>::new(
        source_rate as usize,
        target_rate as usize,
        samples.len(),
        1,
        1,
    )
    .expect("failed to create resampler");

    let input = vec![samples.to_vec()];
    match resampler.process(&input, None) {
        Ok(output) => output.into_iter().next().unwrap_or_default(),
        Err(e) => {
            tracing::warn!("Resample failed: {e}, using original");
            samples.to_vec()
        }
    }
}

// ─── Legacy compatibility ───────────────────────────────────────────────────

/// Legacy VoiceSession for backwards compatibility.
pub struct VoiceSession {
    runtime: Option<VoiceRuntime>,
}

impl VoiceSession {
    pub fn start(
        bridge: Arc<CompanionBridge>,
        ui_weak: slint::Weak<App>,
        voice_config: VoiceConfig,
    ) -> Self {
        let runtime = VoiceRuntime::start(bridge, ui_weak, voice_config);
        runtime.state.activate();
        Self {
            runtime: Some(runtime),
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            rt.stop();
        }
    }
}

impl Drop for VoiceSession {
    fn drop(&mut self) {
        self.stop();
    }
}
