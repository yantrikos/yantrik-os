//! Lines from the app, read within a bound: the shell reads what the app writes, and an app that writes a line without an end
//! must not make the shell hold it all.

use std::io::BufRead;

/// What the next read gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    /// A whole line, without its newline.
    Line(String),
    /// A line longer than the bound: it was read to its end and thrown away, never held.
    TooLong,
    /// The pipe closed.
    Closed,
}

/// The next line of `from`, at most `most` bytes: a longer one is skipped to its newline and not kept.
pub fn next_line<R: BufRead>(from: &mut R, most: usize) -> Next {
    let mut line: Vec<u8> = Vec::new();
    let mut too_long = false;
    let mut any = false;
    loop {
        let buf = match from.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if buf.is_empty() {
            break;
        }
        any = true;
        let (take, found) = match buf.iter().position(|b| *b == b'\n') {
            Some(p) => (p, true),
            None => (buf.len(), false),
        };
        if !too_long {
            if line.len() + take > most {
                too_long = true;
                line.clear();
            } else {
                line.extend_from_slice(&buf[..take]);
            }
        }
        from.consume(take + usize::from(found));
        if found {
            return if too_long { Next::TooLong } else { Next::Line(String::from_utf8_lossy(&line).into_owned()) };
        }
    }
    match (any, too_long) {
        (false, _) => Next::Closed,
        (true, true) => Next::TooLong,
        (true, false) => Next::Line(String::from_utf8_lossy(&line).into_owned()),
    }
}
