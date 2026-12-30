//! A single, sealed speech process. Start on a background thread at the press,
//! alongside capture. Drop off the UI thread on disarm or idle expiry.
#![cfg(target_os = "linux")]

use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
#[cfg(test)]
use std::{io, time::Instant};

use yantrik_sandbox::{base_args, find_tool, sealing_descriptors, seccomp};
use yantrik_sealed_pipe::{Exchange, Header, Pipe};
use zeroize::Zeroizing;

mod wire;
use wire::{MAX_SAMPLES, MAX_TEXT, READY};

pub use yantrik_sealed_pipe::Error;

const STARTUP: Duration = Duration::from_secs(20);
const DECODE: Duration = Duration::from_secs(15);

pub struct Worker {
    pipe: Pipe,
}

/// The pipe's own state (`child`) is the worker's too.
impl std::ops::Deref for Worker {
    type Target = Pipe;
    fn deref(&self) -> &Pipe {
        &self.pipe
    }
}

impl Worker {
    /// A cancelled turn can still leave the worker ready when no byte was sent.
    pub fn is_stopped(&self) -> bool {
        self.child.is_none()
    }

    /// Wait for the recognizer to load. The predicate must stay tied to this
    /// press, including when the user locks or changes session while loading.
    pub fn start(valid: impl Fn() -> bool) -> Result<Self, Error> {
        Self::sealed(
            Path::new("/opt/yantrik/lib/hearing"),
            Path::new("/opt/yantrik/models/parakeet"),
            valid,
        )
    }

    fn sealed(runtime: &Path, models: &Path, valid: impl Fn() -> bool) -> Result<Self, Error> {
        let filter = seccomp::as_pipe().map_err(|_| Error::Unavailable)?;
        let mut command = Command::new(find_tool("bwrap").ok_or(Error::Unavailable)?);
        command
            .args(base_args(Path::new("/")).map_err(|_| Error::Unavailable)?)
            .arg("--ro-bind")
            .arg(runtime)
            .arg("/hearing")
            .arg("--ro-bind")
            .arg(models)
            .arg("/model")
            .args([
                "--chdir",
                "/",
                "--setenv",
                "MALLOC_ARENA_MAX",
                "2",
                "--",
                "/hearing/yantrik-hearing",
            ]);
        sealing_descriptors(&mut command, filter.as_raw_fd());
        Self::spawn(command, valid, STARTUP)
    }

    fn spawn(
        command: Command,
        valid: impl Fn() -> bool,
        limit: Duration,
    ) -> Result<Self, Error> {
        let pipe = Pipe::spawn(command, "hearing-owner", &READY, valid, limit)?;
        Ok(Self { pipe })
    }

    /// Mono, 16 kHz, one complete turn. An empty answer means no speech.
    /// The caller owns capture and must still check the ticket on the UI
    /// thread before displaying the answer.
    pub fn transcribe(
        &mut self,
        samples: &[f32],
        valid: impl Fn() -> bool,
    ) -> Result<String, Error> {
        self.request(samples, valid, DECODE)
    }

    fn request(
        &mut self,
        samples: &[f32],
        valid: impl Fn() -> bool,
        limit: Duration,
    ) -> Result<String, Error> {
        self.pipe.request(
            valid,
            limit,
            || {
                if !(1..=MAX_SAMPLES).contains(&samples.len()) || !samples.iter().all(|x| x.is_finite()) {
                    return Err(Error::Invalid);
                }
                Ok(())
            },
            |io, turn, sent| exchange(io, turn, samples, sent),
        )
    }
}

fn exchange(io: &Exchange, turn: u64, samples: &[f32], sent: &mut bool) -> Result<String, Error> {
    io.write(&Header::encode(turn, samples.len()), sent)?;
    let mut buf = Zeroizing::new([0u8; 8192]);
    for part in samples.chunks(buf.len() / 4) {
        for (dst, x) in buf.chunks_exact_mut(4).zip(part) {
            dst.copy_from_slice(&x.to_le_bytes());
        }
        io.write(&buf[..4 * part.len()], sent)?;
    }
    let mut header = [0; Header::SIZE];
    io.read(&mut header)?;
    let len = Header::decode(header, turn, 0..=MAX_TEXT)?;
    let mut reply = Zeroizing::new(vec![0; len]);
    io.read(&mut reply)?;
    let text = std::str::from_utf8(&reply).map_err(|_| Error::Invalid)?;
    let text = if text.trim().is_empty() { "" } else { text };
    // Reject misleading display strings in full, never strip controls from words.
    if text.chars().any(|c| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' |
            '\u{2060}'..='\u{2069}' | '\u{feff}')
    }) {
        return Err(Error::Invalid);
    }
    io.check()?;
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests;
