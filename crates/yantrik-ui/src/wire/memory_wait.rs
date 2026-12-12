//! How long the Memory screen waits for an answer before it says so.
//!
//! VM 520, 4 October, OS ace075fd: the screen sat on "1049 stored · searching" over an empty
//! body for as long as the companion was busy, because the wait had no end and the empty state
//! is hidden while a search is running. The newest memories no longer wait on the companion
//! (`crate::memory_reader`), but a search still does — it needs the companion's embedder — and so
//! does the listing when the store can only be read through the engine. Whatever it waits on,
//! the screen gives up after [`BUSY_AFTER`] and offers Retry. Never a blank page.
use std::time::{Duration, Instant};

/// How long a memory search or listing may run before the screen says the memories are busy.
pub const BUSY_AFTER: Duration = Duration::from_secs(3);

/// Where one wait stands.
#[derive(Debug, PartialEq)]
pub enum Wait<T> {
    /// No answer yet, and still within [`BUSY_AFTER`].
    Pending,
    /// The answer.
    Answered(T),
    /// No answer in time: the screen says so and offers Retry.
    Busy,
}

/// Judge a wait that began at `started`, at `now`, given what (if anything) has arrived. An
/// answer that arrives at the deadline still counts: the person asked for it.
pub fn poll<T>(started: Instant, now: Instant, reply: Option<T>) -> Wait<T> {
    match reply {
        Some(answer) => Wait::Answered(answer),
        None if now.saturating_duration_since(started) >= BUSY_AFTER => Wait::Busy,
        None => Wait::Pending,
    }
}

/// Judge a wait on a reply channel: an answer, or the deadline, or the sender being gone
/// (a reply that can never come ends the wait at once, as the deadline would later). #1615.
pub fn poll_channel<T>(started: Instant, now: Instant, rx: &crossbeam_channel::Receiver<T>) -> Wait<T> {
    match rx.try_recv() {
        Ok(answer) => Wait::Answered(answer),
        Err(crossbeam_channel::TryRecvError::Disconnected) => Wait::Busy,
        Err(crossbeam_channel::TryRecvError::Empty) => poll(started, now, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_ends_in_an_answer_or_in_busy_never_in_nothing() {
        let t0 = Instant::now();
        assert_eq!(poll::<u8>(t0, t0, None), Wait::Pending);
        assert_eq!(poll::<u8>(t0, t0 + Duration::from_millis(2900), None), Wait::Pending);
        assert_eq!(poll::<u8>(t0, t0 + BUSY_AFTER, None), Wait::Busy, "the deadline itself is busy");
        assert_eq!(poll::<u8>(t0, t0 + Duration::from_secs(10), None), Wait::Busy);
        assert_eq!(poll(t0, t0 + Duration::from_millis(10), Some(7)), Wait::Answered(7));
        assert_eq!(poll(t0, t0 + BUSY_AFTER, Some(7)), Wait::Answered(7), "an answer at the deadline counts");
    }

    #[test]
    fn a_channel_wait_ends_when_the_sender_is_gone_or_the_deadline_passes() {
        let t0 = Instant::now();
        let (tx, rx) = crossbeam_channel::unbounded::<u8>();
        assert_eq!(poll_channel(t0, t0, &rx), Wait::Pending);
        tx.send(3).unwrap();
        assert_eq!(poll_channel(t0, t0, &rx), Wait::Answered(3));
        assert_eq!(poll_channel(t0, t0 + BUSY_AFTER, &rx), Wait::Busy, "deadline");
        drop(tx);
        assert_eq!(poll_channel(t0, t0, &rx), Wait::Busy, "sender gone");
    }
}
