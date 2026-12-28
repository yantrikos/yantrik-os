//! One question to the egress proxy's control socket and its one line of answer, with a limit in time and in size for the whole
//! answer (#2049, web 2c). Read on the shell's UI thread: a proxy that trickles a byte at a time, or never ends its line, must not
//! hold it. No answer in time is no answer (`None`): the caller asks the person, as it does when the proxy is not there.

use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// The whole answer, from the first write to the last byte: one limit, not one for each read.
pub const TOTAL: Duration = Duration::from_millis(500);
/// The most an answer about the proxy itself may be (`status`).
pub const MOST: usize = 64 * 1024;
/// The most the whole ledger may be (`seen`): up to 4,096 destinations, each with up to 14 days of counts. At 64 KiB a few
/// hundred destinations were enough for "Its connections could not be read." for good (review of #2080).
pub const MOST_SEEN: usize = 4 * 1024 * 1024;

/// `question` (one line) to the socket at `socket`, and its one line of answer. `None` when it is not there, does not answer in
/// `total`, answers with more than `most` bytes, or does not end its line.
pub fn ask(socket: &Path, question: &str, total: Duration, most: usize) -> Option<String> {
    let began = Instant::now();
    // By the same limit: a proxy that hangs with a full queue takes nobody in, and `UnixStream::connect` waits for it.
    let mut stream = crate::ask_window_reading::connect_by(socket.to_str()?, began + total).ok()?;
    stream.set_write_timeout(Some(total)).ok()?;
    writeln!(stream, "{question}").ok()?;
    let mut answer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = total.checked_sub(began.elapsed()).filter(|left| !left.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        // Only what came now is looked through: over the whole of it again and again, a long ledger took longer than its limit.
        let end = chunk[..n].iter().position(|b| *b == b'\n');
        answer.extend_from_slice(&chunk[..end.unwrap_or(n)]);
        if end.is_some() {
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
