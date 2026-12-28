//! One question to the egress proxy's control socket and its one line of answer, with a limit in time and in size for the whole
//! answer (#2049, web 2c). Read on the shell's UI thread: a proxy that trickles a byte at a time, or never ends its line, must not
//! hold it. No answer in time is no answer (`None`): the caller asks the person, as it does when the proxy is not there.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// The whole answer, from the first write to the last byte: one limit, not one for each read.
pub const TOTAL: Duration = Duration::from_millis(500);
/// The most an answer may be.
pub const MOST: usize = 64 * 1024;

/// `question` (one line) to the socket at `socket`, and its one line of answer. `None` when it is not there, does not answer in
/// `total`, answers with more than `most` bytes, or does not end its line.
pub fn ask(socket: &Path, question: &str, total: Duration, most: usize) -> Option<String> {
    let began = Instant::now();
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_write_timeout(Some(total)).ok()?;
    writeln!(stream, "{question}").ok()?;
    let mut answer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = total.checked_sub(began.elapsed()).filter(|left| !left.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        answer.extend_from_slice(&chunk[..n]);
        if let Some(end) = answer.iter().position(|b| *b == b'\n') {
            answer.truncate(end);
            break;
        }
        if answer.len() > most {
            return None;
        }
    }
    (answer.len() <= most).then(|| String::from_utf8(answer).ok()).flatten()
}

#[cfg(test)]
#[path = "egress_line_tests.rs"]
mod tests;
