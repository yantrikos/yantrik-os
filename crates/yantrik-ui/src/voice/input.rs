//! A short-lived input stream for one push-to-talk window.
//! Dropping the stream releases the device even on backends without pause support.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use zeroize::{Zeroize, Zeroizing};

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
        anyhow::ensure!(
            (8_000..=192_000).contains(&rate) && config.channels() > 0,
            "invalid microphone format"
        );
        let gate = Arc::new(Mutex::new(MicGate::default()));
        let gap = Arc::new(AtomicBool::new(false));
        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => {
                build::<f32>(&device, &config.config(), ticket, &gate, gap.clone())?
            }
            cpal::SampleFormat::I16 => {
                build::<i16>(&device, &config.config(), ticket, &gate, gap.clone())?
            }
            cpal::SampleFormat::U16 => {
                build::<u16>(&device, &config.config(), ticket, &gate, gap.clone())?
            }
            other => anyhow::bail!("unsupported microphone format {other}"),
        };
        let input = Self {
            stream,
            rate,
            gate,
            gap,
        };
        anyhow::ensure!(ticket.valid(), "voice disarmed");
        // A backend may deliver callbacks as soon as it builds a stream. Keep
        // the gate shut through construction and open it only on this press.
        *input
            .gate
            .lock()
            .map_err(|_| anyhow::anyhow!("input unavailable"))? =
            MicGate::push_to_talk(Instant::now(), rate as usize);
        input.stream.play()?;
        Ok(input)
    }

    pub fn read(&self) -> MicRead {
        read_frame(&self.gate, &self.gap, self.rate as usize / 10)
    }
}

fn read_frame(gate: &Mutex<MicGate>, gap: &AtomicBool, count: usize) -> MicRead {
    let Ok(mut gate) = gate.lock() else {
        return MicRead::Closed;
    };
    if gap.load(Ordering::Acquire) {
        gate.close();
        return MicRead::Overflow;
    }
    gate.read(Instant::now(), count)
}

// The callback owns this preallocated half-second buffer. The reader can
// briefly hold the gate without blocking the audio thread or losing words.
struct Pending {
    samples: Zeroizing<Vec<f32>>,
    limit: usize,
}

impl Pending {
    fn new(rate: usize) -> Self {
        let limit = rate / 2;
        Self {
            samples: Zeroizing::new(Vec::with_capacity(limit)),
            limit,
        }
    }

    fn accept(
        &mut self,
        gate: &Mutex<MicGate>,
        gap: &AtomicBool,
        valid: bool,
        mono: impl Iterator<Item = f32>,
    ) {
        if !valid || gap.load(Ordering::Acquire) {
            self.samples.zeroize();
            gap.store(true, Ordering::Release);
            return;
        }
        if let Ok(mut g) = gate.try_lock() {
            g.accept(Instant::now(), self.samples.iter().copied().chain(mono));
            if !self.samples.is_empty() {
                self.samples.zeroize();
            }
            return;
        }
        for sample in mono {
            if self.samples.len() == self.limit {
                self.samples.zeroize();
                gap.store(true, Ordering::Release);
                return;
            }
            self.samples.push(sample);
        }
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
    let mut pending = Pending::new(config.sample_rate.0 as usize);
    let audio = gate.clone();
    let failure = gate.clone();
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mono = data.chunks_exact(channels).map(|frame| {
                frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / channels as f32
            });
            pending.accept(&audio, &gap, ticket.valid(), mono);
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
    fn repeated_contention_delivers_each_sample_in_order() {
        let gate = Mutex::new(MicGate::push_to_talk(Instant::now(), 16_000));
        let gap = AtomicBool::new(false);
        let mut pending = Pending::new(16_000);
        for i in 0..100 {
            let start = i * 480;
            let busy = gate.lock().unwrap();
            for at in [start, start + 160] {
                pending.accept(&gate, &gap, true, (at..at + 160).map(|n| n as f32));
            }
            drop(busy);
            pending.accept(
                &gate,
                &gap,
                true,
                (start + 320..start + 480).map(|n| n as f32),
            );
            let MicRead::Audio(frame) = read_frame(&gate, &gap, 480) else {
                panic!("lost frame")
            };
            assert!(frame.into_iter().eq((start..start + 480).map(|n| n as f32)));
            assert!(matches!(read_frame(&gate, &gap, 1), MicRead::Pending));
        }
    }

    #[test]
    fn half_a_second_is_bounded_and_cancel_discards_the_backlog() {
        for cancel in [true, false] {
            let gate = Mutex::new(MicGate::push_to_talk(Instant::now(), 16_000));
            let gap = AtomicBool::new(false);
            let mut pending = Pending::new(16_000);
            let busy = gate.lock().unwrap();
            pending.accept(&gate, &gap, true, [0.3; 8000].into_iter());
            assert!(!gap.load(Ordering::Acquire));
            pending.accept(&gate, &gap, !cancel, [0.4].into_iter());
            assert!(pending.samples.is_empty());
            drop(busy);
            pending.accept(&gate, &gap, true, [0.5].into_iter());
            assert!(matches!(read_frame(&gate, &gap, 1), MicRead::Overflow));
        }
    }
}
