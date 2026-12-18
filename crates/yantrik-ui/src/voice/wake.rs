//! The keyword worker owns one input for both stages. No pre-trigger audio
//! crosses into the utterance, no file or socket can submit a detection.
use super::{mind, show_lens, Input, Ticket, CANCELLED, LISTENING};
use crate::App;
use slint::Model;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use yantrik_wake::{Detector, THRESHOLD};

static PLAYING: AtomicUsize = AtomicUsize::new(0);

pub(super) fn playing() -> bool {
    PLAYING.load(Ordering::SeqCst) != 0
}

/// Cover the whole blocking TTS call, including simultaneous speakers.
/// Invalidate an armed interval even for playback shorter than one hop.
pub(crate) struct Playback;

impl Playback {
    pub(crate) fn begin() -> Self {
        PLAYING.fetch_add(1, Ordering::SeqCst);
        super::PLAYBACK_EPOCH.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        PLAYING.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn listen(ui: &slint::Weak<App>, ticket: Ticket) -> Result<(Input, Option<String>), &'static str> {
    let input = Input::open(ticket).map_err(|_| "Check that a microphone is connected and unmuted.")?;
    let mut detector =
        Detector::new(input.rate).ok_or("The microphone needs a sample rate of at least 16 kHz.")?;
    let weak = ui.clone();
    let (ready, ack) = std::sync::mpsc::sync_channel(1);
    crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        if let Some(ui) = weak.upgrade() {
            if ticket.valid() && ui.get_voice_choice() == 1 {
                ui.set_wake_ready(true);
                let _ = ready.send(());
            }
        }
    })
    .map_err(|_| CANCELLED)?;
    ack.recv_timeout(Duration::from_millis(750)).map_err(|_| CANCELLED)?;
    input.start(ticket).map_err(|_| "I couldn’t start the microphone.")?;
    let mut last_input = std::time::Instant::now();
    loop {
        if !ticket.valid() {
            return Err(CANCELLED);
        }
        if !input.open_now() || last_input.elapsed() > Duration::from_secs(2) {
            return Err("Wake listening stopped. Check the microphone.");
        }
        let Some(samples) = input.keyword_chunk() else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        last_input = std::time::Instant::now();
        if samples
            .into_iter()
            .any(|x| detector.sample(x).is_some_and(|s| s >= THRESHOLD))
        {
            break;
        }
    }
    drop(detector);
    if !ticket.valid() || !input.triggered() {
        return Err(CANCELLED);
    }
    // Bind the request to the mind selected at wake, never the one selected
    // minutes ago at opt-in. The same stream buffers the first words meanwhile.
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let weak = ui.clone();
    crate::timer_census::post(concat!(file!(), ":", line!()), move || {
        let Some(ui) = weak.upgrade() else { return };
        if !ticket.valid() || ui.get_voice_choice() != 1 || ui.get_pending_approvals().row_count() > 0 {
            return;
        }
        if !show_lens(&ui) {
            return;
        }
        ui.set_wake_ready(false);
        ui.set_voice_transcribed("".into());
        ui.set_voice_state(LISTENING);
        ui.set_voice_active(true);
        let _ = tx.send(mind());
    })
    .map_err(|_| CANCELLED)?;
    let chosen = rx
        .recv_timeout(Duration::from_millis(750))
        .map_err(|_| CANCELLED)?;
    Ok((input, chosen))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_then_request_passes_only_the_next_audio_to_vad() {
        use std::time::Instant;
        use yantrik_companion::voice::{mic_gate::MicGate, Utterance, VADEvent};
        let pcm = |bytes: &[u8]| {
            bytes
                .chunks_exact(2)
                .map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.)
                .collect::<Vec<_>>()
        };
        let mut detector = Detector::new(16000).unwrap();
        let word = pcm(include_bytes!("../../../yantrik-wake/src/yan-trick.pcm"));
        let request = pcm(&include_bytes!("open-notes.wav")[44..]);
        for pause in [0, 16000] {
            let now = Instant::now();
            let mut gate = MicGate::keyword(16000);
            let mut utterance = Utterance::new(0.01, 800);
            let mut stream = vec![0.; 16000];
            stream.extend_from_slice(&word);
            let word_end = stream.len();
            stream.resize(word_end + pause, 0.);
            stream.extend_from_slice(&request);
            let mut at = None;
            let mut ended = false;
            for (i, block) in stream.chunks_exact(320).enumerate() {
                gate.accept(now, block.iter().copied());
                if at.is_none() {
                    let chunk = gate.chunk(now, 320).unwrap();
                    if chunk
                        .into_iter()
                        .any(|x| detector.sample(x).is_some_and(|s| s >= THRESHOLD))
                    {
                        at = Some(320 * (i + 1));
                        assert!(gate.triggered(now, 16000));
                    }
                } else if let Some(chunk) = gate.chunk(now, 1600) {
                    if utterance.push(&chunk) == VADEvent::EndOfSpeech {
                        ended = true;
                        break;
                    }
                }
            }
            let at = at.expect("a wake");
            assert!(at <= word_end, "woke before the request");
            assert!(ended);
            let captured = utterance.into_samples();
            assert!(captured.len() >= 16000);
            assert!(stream[at..]
                .windows(captured.len())
                .step_by(1600)
                .any(|w| w == captured));
            detector = Detector::new(16000).unwrap();
        }
    }

    #[test]
    fn overlapping_playback_discards_even_a_very_short_wake_interval() {
        let old = Ticket::for_input(true);
        let first = Playback::begin();
        let second = Playback::begin();
        assert!(!Ticket::for_input(true).valid());
        drop(first);
        assert!(playing());
        drop(second);
        assert!(!old.valid());
        assert_ne!(old.playback, Ticket::for_input(true).playback);
    }
}
