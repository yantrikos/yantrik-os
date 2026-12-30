use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::exchange::{check, Exchange};
use super::Error;

const POLL: Duration = Duration::from_millis(10);

// Linux sends --die-with-parent's signal when the *forking thread* exits.
// Keep that thread until the child is reaped, even across a caller handoff.
pub struct Process {
    stop: mpsc::Sender<()>,
    owner: thread::JoinHandle<()>,
}

impl Process {
    fn launch(mut command: Command, name: &'static str) -> Result<Self, Error> {
        let (started, result) = mpsc::channel();
        let (stop, ending) = mpsc::channel();
        let owner = thread::Builder::new()
            .name(name.into())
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

/// A child and its private socket. `child` is `None` once it was retired.
pub struct Pipe {
    pub child: Option<Process>,
    channel: UnixStream,
    turn: u64,
}

impl Pipe {
    /// Start `command` with the socket as its stdin and stdout, on a thread of its own, and wait for `ready`.
    /// `valid` is the ticket: it must stay tied to the request, including while the child loads.
    pub fn spawn(
        mut command: Command,
        name: &'static str,
        ready: &[u8],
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
        let pipe = Self {
            child: Some(Process::launch(command, name)?),
            channel,
            turn: 0,
        };
        let mut greeting = vec![0; ready.len()];
        let io = Exchange {
            channel: &pipe.channel,
            valid: &valid,
            deadline,
        };
        io.read(&mut greeting)?;
        if greeting != ready {
            return Err(Error::Invalid);
        }
        Ok(pipe)
    }

    /// One numbered turn. `prepare` runs after the ticket and the deadline were checked, and before
    /// a byte goes out; `body` gets the exchange, the turn number and the flag to set when a byte was sent.
    /// A cancellation or a timeout before the first byte leaves the pipe untouched; after that, and for any other failure,
    /// framing is lost and the child is retired.
    pub fn request<T>(
        &mut self,
        valid: impl Fn() -> bool,
        limit: Duration,
        prepare: impl FnOnce() -> Result<(), Error>,
        body: impl FnOnce(&Exchange, u64, &mut bool) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.child.is_none() {
            return Err(Error::Stopped);
        }
        let deadline = Instant::now() + limit;
        check(&valid, deadline)?;
        prepare()?;
        let turn = self.turn.checked_add(1).ok_or(Error::Stale)?;
        let io = Exchange {
            channel: &self.channel,
            valid: &valid,
            deadline,
        };
        let mut sent = false;
        let result = body(&io, turn, &mut sent);
        if result.is_ok() {
            self.turn = turn;
        } else if sent || !matches!(result, Err(Error::Cancelled | Error::Timeout)) {
            self.stop();
        }
        result
    }

    /// End the child and wait for it. Never on a thread that draws.
    pub fn stop(&mut self) {
        if let Some(child) = self.child.take() {
            drop(child.stop);
            let _ = child.owner.join();
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.stop();
    }
}
