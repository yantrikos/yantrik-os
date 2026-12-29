//! No microphone, arguments, filenames from the pipe or text on stderr.
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::process::ExitCode;
use yantrik_hearing::Error;

#[cfg(has_sherpa)]
mod parakeet;
#[cfg(any(test, has_sherpa))]
mod server;
#[cfg(any(test, has_sherpa))]
mod wire;

fn main() -> ExitCode {
    if run().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run() -> Result<(), Error> {
    for (resource, bytes) in [
        (libc::RLIMIT_CORE, 0),
        // Allow headroom for a full 30 s turn (see the measured peak in README).
        (libc::RLIMIT_AS, 2304 * 1024 * 1024),
    ] {
        let lim = libc::rlimit {
            rlim_cur: bytes,
            rlim_max: bytes,
        };
        // SAFETY: the limit lives through the call and applies only to this process.
        if unsafe { libc::setrlimit(resource, &lim) } != 0 {
            return Err(Error::Unavailable);
        }
    }
    // Avoid stdio read-ahead keeping a copy of speech in a global buffer.
    let input = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|_| Error::Stopped)?;
    let output = io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .map_err(|_| Error::Stopped)?;
    recognize(std::fs::File::from(input), std::fs::File::from(output))
}

#[cfg(has_sherpa)]
fn recognize(input: impl Read, output: impl Write) -> Result<(), Error> {
    let mut recognizer = parakeet::Parakeet::load()?;
    server::serve(input, output, |samples| recognizer.decode(samples))
}

#[cfg(not(has_sherpa))]
fn recognize(_: impl Read, _: impl Write) -> Result<(), Error> {
    // No SDK in a source-only build. Do not acknowledge readiness.
    Err(Error::Unavailable)
}
