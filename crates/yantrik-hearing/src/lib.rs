//! A single, sealed speech process. Start on a background thread at the press,
//! alongside capture. Drop off the UI thread on disarm or idle expiry.
#![cfg(target_os = "linux")]

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use yantrik_sandbox::{base_args, find_tool, sealing_descriptors, seccomp};
use zeroize::Zeroizing;

mod wire;
use wire::{Header, MAX_SAMPLES, MAX_TEXT, READY};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("speech worker unavailable")]
    Unavailable,
    #[error("speech worker stopped")]
    Stopped,
    #[error("speech turn cancelled")]
    Cancelled,
    #[error("speech worker deadline exceeded")]
    Timeout,
    #[error("invalid speech frame")]
    Invalid,
    #[error("unexpected speech turn")]
    Stale,
}

const STARTUP: Duration = Duration::from_secs(20);
const DECODE: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(10);

pub struct Worker {
    child: Option<Process>,
    channel: UnixStream,
    turn: u64,
}

// Linux sends --die-with-parent's signal when the *forking thread* exits.
// Keep that thread until the child is reaped, even across a caller handoff.
struct Process {
    stop: mpsc::Sender<()>,
    owner: thread::JoinHandle<()>,
}

impl Process {
    fn launch(mut command: Command) -> Result<Self, Error> {
        let (started, result) = mpsc::channel();
        let (stop, ending) = mpsc::channel();
        let owner = thread::Builder::new()
            .name("hearing-owner".into())
            .spawn(move || {
                let Ok(mut child) = command.spawn() else {
                    return;
                };
                drop(command); // close our duplicate socket ends so a crash yields EOF
                if started.send(()).is_ok() {
                    let _ = ending.recv();
                }
                let _ = child.kill();
                let _ = child.wait();
            })
            .map_err(|_| Error::Unavailable)?;
        result.recv().map_err(|_| Error::Unavailable)?;
        Ok(Self { stop, owner })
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
        mut command: Command,
        valid: impl Fn() -> bool,
        limit: Duration,
    ) -> Result<Self, Error> {
        let deadline = Instant::now() + limit;
        check(&valid, deadline)?;
        let (channel, peer) = UnixStream::pair().map_err(|_| Error::Unavailable)?;
        let input = peer.try_clone().map_err(|_| Error::Unavailable)?;
        channel
            .set_read_timeout(Some(POLL))
            .map_err(|_| Error::Unavailable)?;
        channel
            .set_write_timeout(Some(POLL))
            .map_err(|_| Error::Unavailable)?;
        command
            .env_clear()
            .current_dir("/")
            .stdin(OwnedFd::from(input))
            .stdout(OwnedFd::from(peer))
            .stderr(Stdio::null());
        let worker = Self {
            child: Some(Process::launch(command)?),
            channel,
            turn: 0,
        };
        let mut ready = [0; READY.len()];
        let io = Exchange {
            channel: &worker.channel,
            valid: &valid,
            deadline,
        };
        io.read(&mut ready)?;
        if ready != READY {
            return Err(Error::Invalid);
        }
        Ok(worker)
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
        if self.child.is_none() {
            return Err(Error::Stopped);
        }
        let deadline = Instant::now() + limit;
        check(&valid, deadline)?;
        if !(1..=MAX_SAMPLES).contains(&samples.len()) || !samples.iter().all(|x| x.is_finite()) {
            return Err(Error::Invalid);
        }
        let turn = self.turn.checked_add(1).ok_or(Error::Stale)?;
        let io = Exchange {
            channel: &self.channel,
            valid: &valid,
            deadline,
        };
        // Cancellation before the first byte leaves the pipe untouched.
        // After that, a failed exchange loses framing and must retire it.
        let mut sent = false;
        let result = io.exchange(turn, samples, &mut sent);
        if result.is_ok() {
            self.turn = turn;
        } else if sent || !matches!(result, Err(Error::Cancelled | Error::Timeout)) {
            self.stop();
        }
        result
    }

    fn stop(&mut self) {
        if let Some(child) = self.child.take() {
            drop(child.stop);
            let _ = child.owner.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

fn check(valid: &dyn Fn() -> bool, deadline: Instant) -> Result<(), Error> {
    if !valid() {
        return Err(Error::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    Ok(())
}

// A relative socket timeout alone would let a trickle of bytes keep a turn
// alive indefinitely. Check one absolute deadline and the ticket on both paths.
struct Exchange<'a> {
    channel: &'a UnixStream,
    valid: &'a dyn Fn() -> bool,
    deadline: Instant,
}
impl Exchange<'_> {
    fn exchange(&self, turn: u64, samples: &[f32], sent: &mut bool) -> Result<String, Error> {
        self.write(&Header::encode(turn, samples.len()), sent)?;
        let mut buf = Zeroizing::new([0u8; 8192]);
        for part in samples.chunks(buf.len() / 4) {
            for (dst, x) in buf.chunks_exact_mut(4).zip(part) {
                dst.copy_from_slice(&x.to_le_bytes());
            }
            self.write(&buf[..4 * part.len()], sent)?;
        }
        let mut header = [0; Header::SIZE];
        self.read(&mut header)?;
        let len = Header::decode(header, turn, 0..=MAX_TEXT)?;
        let mut reply = Zeroizing::new(vec![0; len]);
        self.read(&mut reply)?;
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
        check(self.valid, self.deadline)?;
        Ok(text.to_owned())
    }

    fn step(&self, op: impl FnOnce(&UnixStream) -> io::Result<usize>) -> Result<usize, Error> {
        check(self.valid, self.deadline)?;
        let result = op(self.channel);
        let progress = match result {
            Ok(0) => Err(Error::Stopped),
            Ok(n) => Ok(n),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(0)
            }
            Err(_) => Err(Error::Stopped),
        }?;
        check(self.valid, self.deadline)?;
        Ok(progress)
    }
    fn read(&self, mut buf: &mut [u8]) -> Result<(), Error> {
        while !buf.is_empty() {
            let n = self.step(|mut pipe| pipe.read(buf))?;
            buf = &mut buf[n..];
        }
        Ok(())
    }
    fn write(&self, mut buf: &[u8], sent: &mut bool) -> Result<(), Error> {
        while !buf.is_empty() {
            let n = self.step(|mut pipe| {
                let n = pipe.write(buf)?;
                *sent |= n > 0;
                Ok(n)
            })?;
            buf = &buf[n..];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
