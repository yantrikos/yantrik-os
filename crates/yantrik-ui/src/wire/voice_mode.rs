//! Voice mode wiring — push-to-talk hotkey, runtime lifecycle, context snapshots.
//!
//! The VoiceRuntime is started once at boot and lives for the entire session.
//! Super+Space (or mic button) activates listening. The runtime handles:
//! - VAD → STT → LLM → TTS pipeline
//! - Follow mode (15s window for back-and-forth)
//! - Barge-in detection during TTS playback
//! - OS context injection for each voice turn

use std::sync::Arc;

use slint::ComponentHandle;

use crate::app_context::AppContext;
use crate::voice::{VoiceMode, VoiceRuntime};
use crate::App;

/// Wire voice callbacks and start the persistent voice runtime.
pub fn wire(ui: &App, ctx: &AppContext) {
    // Start the voice runtime (persistent — lives for entire session)
    let runtime = VoiceRuntime::start(
        ctx.bridge.clone(),
        ui.as_weak(),
        ctx.voice_config.clone(),
    );
    let voice_state = runtime.state.clone();

    // Store runtime in a leaked Arc so it lives forever
    // (the runtime thread will shut down when the app exits)
    let _runtime = Arc::new(runtime);
    let runtime_keep = _runtime.clone();

    // ── Context snapshot ticker ──
    // Every 500 ms while voice is on (or has just been asked for), capture the OS state and give it
    // to the voice runtime, so the next turn has fresh context. Voice off: stopped (#1615). The
    // mic button and the hotkey wake it; it stops itself after a few quiet passes with voice idle
    // (the runtime leaves Idle a moment after `activate`).
    let ctx_ticker = {
        let state_ctx = voice_state.clone();
        let ui_weak_ctx = ui.as_weak();
        let idle_passes = std::cell::Cell::new(0u32);
        crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), std::time::Duration::from_millis(500), move || {
            let idle = voice_is_off(state_ctx.mode(), state_ctx.is_shutdown());
            idle_passes.set(next_idle_passes(idle_passes.get(), idle, state_ctx.starting()));
            if !idle {
                if let Some(ui) = ui_weak_ctx.upgrade() {
                    state_ctx.set_context(capture_os_context(&ui));
                }
            }
            voice_context_wanted(idle_passes.get())
        })
    };

    // ── Mic button pressed — activate voice (same as hotkey) ──
    let state_mic = voice_state.clone();
    let ticker_mic = ctx_ticker.clone();
    let ui_weak_mic = ui.as_weak();
    ui.on_mic_pressed(move || {
        let current = state_mic.mode();
        match current {
            VoiceMode::Idle => {
                state_mic.activate();
                if let Some(ui) = ui_weak_mic.upgrade() {
                    state_mic.set_context(capture_os_context(&ui));
                }
                ticker_mic.wake();
                if let Some(ui) = ui_weak_mic.upgrade() {
                    ui.set_companion_status("listening".into());
                }
                tracing::info!("Voice: mic button → activate");
            }
            VoiceMode::Speaking => {
                // Barge-in via button
                state_mic.activate();
                tracing::info!("Voice: mic button → barge-in");
            }
            VoiceMode::Following => {
                // Already in follow mode, just ensure listening
                tracing::info!("Voice: mic button in follow mode (already listening)");
            }
            _ => {}
        }
    });

    // ── Cancel voice — force idle ──
    let state_cancel = voice_state.clone();
    let ui_weak_cancel = ui.as_weak();
    ui.on_cancel_voice(move || {
        // Force back to idle by sending shutdown + restart? No — just set idle mode.
        // The runtime will see this on next loop iteration.
        // For now, we use the activate mechanism in reverse.
        // Actually, let's add a proper cancel: just store idle mode directly.
        state_cancel.shutdown();
        if let Some(ui) = ui_weak_cancel.upgrade() {
            ui.set_voice_active(false);
            ui.set_companion_status("idle".into());
        }
        tracing::info!("Voice: cancelled");
    });

    // ── Global hotkey: Super+Space ──
    // This is wired in the Slint key handler (app.slint) which calls voice-hotkey-pressed()
    let state_hotkey = voice_state.clone();
    let ticker_hotkey = ctx_ticker.clone();
    let ui_weak_hotkey = ui.as_weak();
    ui.on_voice_hotkey_pressed(move || {
        let current = state_hotkey.mode();
        match current {
            VoiceMode::Idle => {
                state_hotkey.activate();
                if let Some(ui) = ui_weak_hotkey.upgrade() {
                    state_hotkey.set_context(capture_os_context(&ui));
                }
                ticker_hotkey.wake();
                if let Some(ui) = ui_weak_hotkey.upgrade() {
                    ui.set_companion_status("listening".into());
                }
            }
            VoiceMode::Speaking => {
                state_hotkey.activate(); // barge-in
            }
            VoiceMode::Following => {
                // User pressed hotkey in follow mode — they want to speak
                // Follow mode is already listening, so this is a no-op
            }
            _ => {}
        }
    });

    // Keep the runtime alive
    std::mem::forget(runtime_keep);
}

/// How many quiet passes (voice idle) the context ticker waits before stopping: the runtime takes
/// a moment to leave Idle after the person asks for voice.
const IDLE_PASSES_BEFORE_STOP: u32 = 4;

/// Voice is off for the ticker's purpose when it is idle or its runtime has been shut down
/// (Cancel leaves the mode wherever it was and the runtime never runs again).
fn voice_is_off(mode: VoiceMode, shutdown: bool) -> bool {
    mode == VoiceMode::Idle || shutdown
}

/// The count of quiet passes after one more: voice idle and not starting adds one; voice on, or
/// still starting (the mode stays Idle while models and the mic load), starts the count again.
fn next_idle_passes(passes: u32, idle: bool, starting: bool) -> u32 {
    if idle && !starting {
        passes + 1
    } else {
        0
    }
}

/// Whether the context ticker has anything left to do, given how many passes in a row found voice idle.
fn voice_context_wanted(idle_passes: u32) -> bool {
    idle_passes < IDLE_PASSES_BEFORE_STOP
}

/// Capture a snapshot of the current OS state for voice context grounding.
fn capture_os_context(ui: &App) -> String {
    let mut ctx = String::new();

    // Active screen / app
    let screen_id = ui.get_current_screen();
    let screen_name = screen_id_to_name(screen_id);
    ctx.push_str(&format!("Active app: {screen_name}\n"));

    // Companion status
    let status = ui.get_companion_status().to_string();
    ctx.push_str(&format!("Companion status: {status}\n"));

    ctx
}

/// Map screen ID to human-readable app name.
fn screen_id_to_name(id: i32) -> &'static str {
    match id {
        0 => "Boot screen",
        1 => "Desktop / Home",
        2 => "Onboarding",
        3 => "Lock screen",
        4 => "Bond screen",
        5 => "Personality",
        6 => "Memory browser",
        7 => "Settings",
        8 => "File manager",
        9 => "Notifications",
        10 => "System info",
        11 => "Image viewer",
        12 => "Text editor",
        13 => "Media player",
        14 => "Terminal",
        15 => "Notes",
        16 => "About",
        17 => "Email",
        18 => "Calendar",
        19 => "Weather",
        20 => "Music player",
        21 => "Package manager / Skill store",
        22 => "Network manager",
        23 => "System monitor",
        _ => "Unknown",
    }
}

#[cfg(test)]
mod at_rest_tests {
    use super::*;

    #[test]
    fn a_voice_that_is_starting_keeps_the_ticker_and_one_that_is_idle_and_not_starting_stops_it() {
        let mut passes = 0;
        for _ in 0..10 {
            passes = next_idle_passes(passes, true, true);
            assert!(voice_context_wanted(passes));
        }
        let mut stopped_after = 0;
        for n in 1..=10 {
            passes = next_idle_passes(passes, true, false);
            if !voice_context_wanted(passes) {
                stopped_after = n;
                break;
            }
        }
        assert_eq!(stopped_after, IDLE_PASSES_BEFORE_STOP);
        assert_eq!(next_idle_passes(3, false, false), 0, "voice on starts the count again");
    }

    #[test]
    fn a_shut_down_voice_is_off_whatever_its_mode_and_stops_the_ticker_even_while_starting() {
        assert!(voice_is_off(VoiceMode::Listening, true));
        assert!(!voice_is_off(VoiceMode::Listening, false));
        assert!(voice_is_off(VoiceMode::Idle, false));
        let mut passes = 0;
        for _ in 0..IDLE_PASSES_BEFORE_STOP {
            // `starting()` is false once shut down, so the count runs.
            passes = next_idle_passes(passes, voice_is_off(VoiceMode::Listening, true), false);
        }
        assert!(!voice_context_wanted(passes));
    }

    #[test]
    fn voice_off_stops_the_context_ticker_and_voice_on_keeps_it() {
        assert!(voice_context_wanted(0));
        assert!(voice_context_wanted(IDLE_PASSES_BEFORE_STOP - 1));
        assert!(!voice_context_wanted(IDLE_PASSES_BEFORE_STOP));
    }
}
