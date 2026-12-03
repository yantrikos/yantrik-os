//! Knowing when the reader has caught up (#1257 round 12, P3).
//!
//! A signal the bus has sent but the service has not yet read is counted nowhere: it may still
//! be in the socket, or in zbus's own queue between its socket reader and the iterator. While the
//! reader is behind, a window signal waiting there would let `complete` read true for the moment
//! the backlog ends and before the signal is counted. So:
//!
//! 1. The reader is **behind** when the next message was already waiting as it finished the last,
//!    [`RUN`] times running, or when it had to drop. Ordinary traffic (a signal every 300 ms
//!    while typing, a short burst from one application) never counts.
//! 2. While behind, `Tally::behind` is set and `complete` reads false.
//! 3. Going behind sends one **barrier**: `Peer.Ping` to the bus on the connection the iterator
//!    reads. Its return comes in order behind everything the bus queued for us before it, through
//!    the socket and zbus's queue alike. The mark is cleared only when *this thread* yields that
//!    return, matched on `reply_serial`. If the reader was behind again meanwhile, a new barrier
//!    goes out instead.
//!
//! Nothing runs when idle: the barrier is sent from a thread that blocks on its channel. One
//! barrier is in flight at a time. A bus that never answers leaves the mark set, which is the
//! honest answer, and grows nothing.

use std::num::NonZeroU32;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{sync_channel, SyncSender};

use crate::signals::{Tally, BUS};

/// The next message waited less than this long: it was already there.
pub const TIGHT: std::time::Duration = std::time::Duration::from_millis(1);

/// Reads in a row that found the next message already waiting, for the reader to be behind.
pub const RUN: u32 = 16;

/// Sends a barrier, and says its serial. `None`: it could not be sent.
pub type Ping<'a> = &'a mut dyn FnMut() -> Option<NonZeroU32>;

#[derive(Default)]
pub struct Catching {
    run: u32,
    /// The barrier in flight.
    pending: Option<NonZeroU32>,
    /// The reader was behind again after the barrier went out.
    tainted: bool,
}

impl Catching {
    /// One read finished. `tight`: the message was already waiting.
    pub fn read(&mut self, tight: bool, tally: &Tally, ping: Ping<'_>) {
        if !tight {
            self.run = 0;
            return;
        }
        self.run += 1;
        if self.run.is_multiple_of(RUN) {
            self.behind(tally, ping);
        }
    }

    /// The reader had to drop a signal.
    pub fn dropped(&mut self, tally: &Tally, ping: Ping<'_>) {
        self.behind(tally, ping);
    }

    fn behind(&mut self, tally: &Tally, ping: Ping<'_>) {
        tally.behind.store(true, Ordering::SeqCst);
        if self.pending.is_some() {
            self.tainted = true;
        } else {
            self.pending = ping();
            self.tainted = false;
        }
    }

    /// A message this thread has just yielded. Only the barrier's own return matters: from the
    /// bus itself, whose name the bus stamps and no peer can claim, since a stranger can guess the
    /// next serial and send a return of its own to end the mark in the middle of its flood.
    pub fn yielded(&mut self, message: &zbus::Message, tally: &Tally, ping: Ping<'_>) {
        let Some(pending) = self.pending else { return };
        let header = message.header();
        if message.message_type() != zbus::message::Type::MethodReturn
            || header.reply_serial() != Some(pending)
            || header.sender().map(|s| s.as_str()) != Some(BUS)
        {
            return;
        }
        self.pending = None;
        if std::mem::take(&mut self.tainted) {
            self.pending = ping();
        } else {
            tally.behind.store(false, Ordering::SeqCst);
        }
    }
}

/// The barrier, sent from a thread of its own so the reader never waits on a write.
pub struct Barrier(SyncSender<zbus::Message>);

impl Barrier {
    /// Starts the sending thread; it ends when the barrier is dropped.
    pub fn start(connection: zbus::blocking::Connection) -> std::io::Result<Self> {
        let (tx, rx) = sync_channel::<zbus::Message>(1);
        std::thread::Builder::new().name("a11y-barrier".into()).spawn(move || {
            for message in rx {
                let _ = connection.send(&message);
            }
        })?;
        Ok(Self(tx))
    }

    /// Queue a `Peer.Ping` to the bus, and say its serial.
    pub fn ping(&self) -> Option<NonZeroU32> {
        let message = zbus::Message::method_call("/org/freedesktop/DBus", "Ping")
            .and_then(|builder| builder.destination(BUS))
            .and_then(|builder| builder.interface("org.freedesktop.DBus.Peer"))
            .and_then(|builder| builder.build(&()))
            .ok()?;
        let serial = message.primary_header().serial_num();
        self.0.try_send(message).ok().map(|()| serial)
    }
}

#[cfg(test)]
#[path = "barrier_tests.rs"]
mod tests;
