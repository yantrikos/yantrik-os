//! How long a check of titles may wait for the calendar (#1987).
//!
//! "mute", "louder", "lock" and "what time is it" are checked against the titles of notes and events, because a person may
//! mean the note called "Mute". The notes are files on disk. The events are the calendar service's, and a service that is up
//! but slow (1.5 s was seen) must not hold those four back for a title: it has this little time, and not back by then means
//! no title, as a service that is not up. The wait is the check's own and does not come out of the reading's budget.

use std::sync::mpsc;
use std::time::Duration;

/// About as long as a calendar that is well gets to answer a list of two months.
pub const AT_HAND: Duration = Duration::from_millis(50);

/// What `read` brings back if it is back within `budget`, else `None`. A read that is late is left to finish on its own thread
/// and its answer is dropped: it is never used afterwards, so a late answer is no answer.
pub fn within<T: Send + 'static>(budget: Duration, read: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    // A thread that cannot be started, or a read that panics, sends nothing: that is no read either.
    std::thread::Builder::new().name("yos-say-at-hand".into()).spawn(move || {
        let _ = tx.send(read());
    }).ok()?;
    rx.recv_timeout(budget).ok().flatten()
}
