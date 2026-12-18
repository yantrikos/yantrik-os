//! A short-lived input stream for one push-to-talk window.
//! Dropping the stream releases the device even on backends without pause support.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use yantrik_companion::voice::mic_gate::MicGate;

use super::Ticket;

pub(super) struct Input {
    stream: cpal::Stream,
    pub rate: u32,
    gate: Arc<Mutex<MicGate>>,
}

impl Input {
    pub fn open(ticket: Ticket) -> anyhow::Result<Self> {
        anyhow::ensure!(ticket.valid(), "voice disarmed");
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| anyhow::anyhow!("no microphone found"))?;
        let config = device.default_input_config()?;
        let rate = config.sample_rate().0;
        anyhow::ensure!(rate >= 10 && config.channels() > 0, "invalid microphone format");
        let gate = Arc::new(Mutex::new(MicGate::default()));
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config.config(), ticket, &gate)?,
            cpal::SampleFormat::I16 => build::<i16>(&device, &config.config(), ticket, &gate)?,
            cpal::SampleFormat::U16 => build::<u16>(&device, &config.config(), ticket, &gate)?,
            other => anyhow::bail!("unsupported microphone format {other}"),
        };
        let input = Self { stream, rate, gate };
        anyhow::ensure!(ticket.valid(), "voice disarmed");
        // A backend may deliver callbacks as soon as it builds a stream. Keep
        // the gate shut through construction and open it only on this press.
        input.stream.play()?;
        *input.gate.lock().map_err(|_| anyhow::anyhow!("input unavailable"))? =
            MicGate::push_to_talk(Instant::now(), rate as usize);
        Ok(input)
    }

    pub fn open_now(&self) -> bool {
        self.gate.lock().is_ok_and(|mut g| g.open(Instant::now()))
    }

    pub fn chunk(&self) -> Option<Vec<f32>> {
        self.gate.lock().ok()?.chunk(Instant::now(), self.rate as usize / 10)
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
            let Ok(mut g) = audio.try_lock() else { return };
            if !ticket.valid() {
                g.close();
                return;
            }
            let mono = data.chunks_exact(channels).map(|frame| {
                frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32
            });
            g.accept(Instant::now(), mono);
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
