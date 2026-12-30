use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Instant;

use super::Error;

pub fn check(valid: &dyn Fn() -> bool, deadline: Instant) -> Result<(), Error> {
    if !valid() {
        return Err(Error::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    Ok(())
}

/// A relative socket timeout alone would let a trickle of bytes keep a turn alive indefinitely. One absolute
/// deadline and the ticket are checked on both paths.
pub struct Exchange<'a> {
    pub(crate) channel: &'a UnixStream,
    pub(crate) valid: &'a dyn Fn() -> bool,
    pub(crate) deadline: Instant,
}

impl Exchange<'_> {
    /// The ticket and the deadline, asked once more (after the last byte of a turn came in).
    pub fn check(&self) -> Result<(), Error> {
        check(self.valid, self.deadline)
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
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(0)
            }
            Err(_) => Err(Error::Stopped),
        }?;
        check(self.valid, self.deadline)?;
        Ok(progress)
    }

    pub fn read(&self, mut buf: &mut [u8]) -> Result<(), Error> {
        while !buf.is_empty() {
            let n = self.step(|mut pipe| pipe.read(buf))?;
            buf = &mut buf[n..];
        }
        Ok(())
    }

    /// `sent` is set as soon as one byte went out: from then on a failed turn has lost its framing.
    pub fn write(&self, mut buf: &[u8], sent: &mut bool) -> Result<(), Error> {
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
