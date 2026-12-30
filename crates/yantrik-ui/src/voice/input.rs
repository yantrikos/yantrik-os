//! A short-lived input stream for one push-to-talk window.
//! Dropping the stream releases the device even on backends without pause support.

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use yantrik_companion::voice::mic_gate::{MicGate, MicRead};

use super::Ticket;

pub(super) struct Input {
    stream: cpal::Stream,
    pub rate: u32,
    gate: Arc<Mutex<MicGate>>,
    gap: Arc<AtomicBool>,
}

impl Input {
    pub fn open(ticket: Ticket) -> anyhow::Result<Self> {
        anyhow::ensure!(ticket.valid(), "voice disarmed");
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| anyhow::anyhow!("no microphone found"))?;
        let config = device.default_input_config()?;
        let rate = config.sample_rate().0;
        anyhow::ensure!((8_000..=192_000).contains(&rate) && config.channels() > 0, "invalid microphone format");
        let gate = Arc::new(Mutex::new(MicGate::default()));
        let gap = Arc::new(AtomicBool::new(false));
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config.config(), ticket, &gate, gap.clone())?,
            cpal::SampleFormat::I16 => build::<i16>(&device, &config.config(), ticket, &gate, gap.clone())?,
            cpal::SampleFormat::U16 => build::<u16>(&device, &config.config(), ticket, &gate, gap.clone())?,
            other => anyhow::bail!("unsupported microphone format {other}"),
        };
        let input = Self { stream, rate, gate, gap };
        anyhow::ensure!(ticket.valid(), "voice disarmed");
        // A backend may deliver callbacks as soon as it builds a stream. Keep
        // the gate shut through construction and open it only on this press.
        *input.gate.lock().map_err(|_| anyhow::anyhow!("input unavailable"))? =
            MicGate::push_to_talk(Instant::now(), rate as usize);
        input.stream.play()?;
        Ok(input)
    }

    pub fn read(&self) -> MicRead {
        read_frame(&self.gate, &self.gap, self.rate as usize / 10)
    }
}

fn read_frame(gate: &Mutex<MicGate>, gap: &AtomicBool, count: usize) -> MicRead {
    let Ok(mut gate) = gate.lock() else { return MicRead::Closed };
    if gap.load(Ordering::Acquire) {
        gate.close();
        return MicRead::Closed;
    }
    gate.read(Instant::now(), count)
}

// A real-time callback must never wait or silently splice two parts of a request.
fn accept_frame(gate: &Mutex<MicGate>, gap: &AtomicBool, valid: bool, mono: impl Iterator<Item = f32>) {
    let Ok(mut gate) = gate.try_lock() else {
        gap.store(true, Ordering::Release);
        return;
    };
    if valid {
        gate.accept(Instant::now(), mono);
    } else {
        gate.close();
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        // Release the mutex before CPAL joins its callback thread.
        if let Ok(mut g) = self.gate.lock() {
            g.close();
        }
    }
}

fn build<T: cpal::SizedSample>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    ticket: Ticket,
    gate: &Arc<Mutex<MicGate>>,
    gap: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let audio = gate.clone();
    let failure = gate.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mono = data.chunks_exact(channels).map(|frame| {
                frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32
            });
            accept_frame(&audio, &gap, ticket.valid(), mono);
        },
        move |err| {
            if let Ok(mut g) = failure.lock() {
                g.close();
            }
            tracing::error!("Microphone error: {err}");
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contended_callback_rejects_even_audio_already_in_the_gate() {
        let gate = Mutex::new(MicGate::push_to_talk(Instant::now(), 16_000));
        let gap = AtomicBool::new(false);
        accept_frame(&gate, &gap, true, [0.3].into_iter());
        let busy = gate.lock().unwrap();
        accept_frame(&gate, &gap, true, [0.4].into_iter());
        drop(busy);
        accept_frame(&gate, &gap, true, [0.5].into_iter());
        assert!(matches!(read_frame(&gate, &gap, 1), MicRead::Closed));
        assert!(!gate.lock().unwrap().open(Instant::now()));
    }
}
