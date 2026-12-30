//! The client: a sealed child, started on a thread of its own, asked for one sentence at a time.
use std::os::fd::{AsRawFd, RawFd};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::wire::{askable, Header, CANNOT, MAX_SOUND, RATE, READY};
use crate::Pcm;
use yantrik_sandbox::{base_args, find_tool, sealing_descriptors, seccomp};
use yantrik_sealed_pipe::{Error, Pipe};

/// The most that the worker has to load.
pub(crate) const STARTUP: Duration = Duration::from_secs(20);
/// Where the program is, in the system that every sealed thing reads (nothing of it is mounted but the system).
const PROGRAM: &str = "/usr/lib/yantrik/yantrik-speaking";
/// What a sentence is expected to take as sound: this many characters a second.
const CHARS_PER_SECOND: usize = 14;

pub struct Worker {
    pipe: Pipe,
}

impl Worker {
    /// Wait for the voice to load. The predicate stays tied to the one who asked, including while it loads.
    pub fn start(valid: impl Fn() -> bool) -> Result<Self, Error> {
        let filter = seccomp::as_pipe().map_err(|_| Error::Unavailable)?;
        let bwrap = find_tool("bwrap").ok_or(Error::Unavailable)?;
        let command = Self::sealed_command(&bwrap, Path::new("/opt/yantrik/lib/hearing"), Path::new("/opt/yantrik/models/kokoro"), filter.as_raw_fd())?;
        Self::spawn(command, valid, STARTUP) // `filter` lives until the child has started
    }

    /// The shared sandbox, with the runtime (the library that the hearing worker brings) and the model read-only, and nothing else.
    pub(crate) fn sealed_command(bwrap: &str, runtime: &Path, models: &Path, filter: RawFd) -> Result<Command, Error> {
        let mut command = Command::new(bwrap);
        command
            .args(base_args(Path::new("/")).map_err(|_| Error::Unavailable)?)
            .arg("--ro-bind")
            .arg(runtime)
            .arg("/hearing")
            .arg("--ro-bind")
            .arg(models)
            .arg("/model")
            .args(["--chdir", "/", "--setenv", "MALLOC_ARENA_MAX", "2", "--", PROGRAM]);
        sealing_descriptors(&mut command, filter);
        Ok(command)
    }

    pub(crate) fn spawn(command: Command, valid: impl Fn() -> bool, limit: Duration) -> Result<Self, Error> {
        Ok(Self { pipe: Pipe::spawn(command, "speaking-owner", &READY, valid, limit)? })
    }

    /// One sentence as sound. Empty when there was nothing to say. A stop (`valid` turning false) before a byte is sent leaves the
    /// worker usable; after that, and on any failure, it is retired and a new one must be started.
    /// A sentence the worker says it cannot make is `Err(Cannot)`: the worker is well and answers the next one.
    pub fn speak(&mut self, text: &str, valid: impl Fn() -> bool) -> Result<Pcm, Error> {
        self.request(text, valid, deadline_for(text))
    }

    /// As [`Worker::speak`], for the first sentence of an answer: a shorter limit.
    pub fn speak_first(&mut self, text: &str, valid: impl Fn() -> bool) -> Result<Pcm, Error> {
        self.request(text, valid, first_deadline_for(text))
    }

    pub(crate) fn request(&mut self, text: &str, valid: impl Fn() -> bool, limit: Duration) -> Result<Pcm, Error> {
        self.exchange(text, valid, limit)?.ok_or(Error::Cannot)
    }

    /// `None`: the worker said it cannot make this sentence (the turn is done, the worker stays).
    fn exchange(&mut self, text: &str, valid: impl Fn() -> bool, limit: Duration) -> Result<Option<Pcm>, Error> {
        self.pipe.request(
            valid,
            limit,
            || if askable(text) { Ok(()) } else { Err(Error::Invalid) },
            |io, turn, sent| {
                io.write(&Header::encode(turn, text.len()), sent)?;
                io.write(text.as_bytes(), sent)?;
                let mut header = [0; Header::SIZE];
                io.read(&mut header)?;
                let len = Header::decode(header, turn, 0..=MAX_SOUND)?;
                if len % 2 != 0 && len != CANNOT.len() {
                    return Err(Error::Invalid);
                }
                let mut sound = vec![0; len];
                io.read(&mut sound)?;
                io.check()?;
                if len == CANNOT.len() && sound != CANNOT {
                    return Err(Error::Invalid);
                }
                Ok((sound != CANNOT).then_some(sound))
            },
        )
    }

    /// Whether the worker is still there (a failed turn retires it).
    pub fn is_alive(&self) -> bool {
        self.pipe.child.is_some()
    }
}

/// The first sentence of an answer is waited for less: 3 s and once the length of sound that is expected for it (a hung worker is
/// heard of sooner, and the answer goes to Piper).
pub fn first_deadline_for(text: &str) -> Duration {
    Duration::from_secs(3) + Duration::from_millis(expected_ms(text))
}

/// The sound that is expected for a text, in milliseconds (at most the longest that may come).
fn expected_ms(text: &str) -> u64 {
    let most_ms = (MAX_SOUND as u64 / 2) * 1000 / RATE as u64;
    ((text.chars().count() * 1000 / CHARS_PER_SECOND) as u64).min(most_ms)
}

/// How long one sentence may take: 5 s and three times the length of sound that is expected for it (at most the longest that may come).
pub fn deadline_for(text: &str) -> Duration {
    Duration::from_secs(5) + Duration::from_millis(3 * expected_ms(text))
}
