//! Listing a folder for path rows without ever making typing wait (#1661).
//!
//! `start` returns at once. A thread of its own places the folder by the mount table
//! (`mounts.rs`), lists it only if it is local, and hands the rows to `deliver`, which posts them
//! back to the window as a command; the window uses them only if the typed text is still the text
//! they were made for. No listing is waited for anywhere.
//!
//! A listing that never ends (a local disk that hangs) is remembered by its mount, and only that
//! mount is refused; a separate cap on the threads in flight, stuck or not, is the last stop.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::mounts::{resolve_local, Mounts};
use super::{files, PathQuery, Row};

/// A listing this old is taken to be stuck, and its mount is refused.
pub const STUCK_AFTER: Duration = Duration::from_secs(2);
/// Listings in flight at once, at most.
pub const IN_FLIGHT_MOST: usize = 8;

/// The listings in flight: which mount each is on once known, and when it started.
#[derive(Default)]
pub struct InFlight {
    next: Mutex<(u64, Vec<(u64, Option<PathBuf>, Instant)>)>,
}

/// One listing in flight; leaving scope ends it.
pub struct Ticket<'a> {
    flight: &'a InFlight,
    id: u64,
}

impl InFlight {
    /// A place for one more listing, or `None` when [`IN_FLIGHT_MOST`] are in flight.
    pub fn start(&self, now: Instant) -> Option<Ticket<'_>> {
        let mut state = self.next.lock().unwrap_or_else(|p| p.into_inner());
        if state.1.len() >= IN_FLIGHT_MOST {
            return None;
        }
        state.0 += 1;
        let id = state.0;
        state.1.push((id, None, now));
        Some(Ticket { flight: self, id })
    }

    /// Whether a listing on `mount` has been going on for [`STUCK_AFTER`].
    pub fn stuck(&self, mount: &Path, now: Instant) -> bool {
        let state = self.next.lock().unwrap_or_else(|p| p.into_inner());
        state.1.iter().any(|(_, m, at)| m.as_deref() == Some(mount) && now.duration_since(*at) >= STUCK_AFTER)
    }

    pub fn count(&self) -> usize {
        self.next.lock().unwrap_or_else(|p| p.into_inner()).1.len()
    }
}

impl Ticket<'_> {
    /// This listing is on `mount`.
    pub fn on(&self, mount: PathBuf) {
        let mut state = self.flight.next.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = state.1.iter_mut().find(|(id, ..)| *id == self.id) {
            entry.1 = Some(mount);
        }
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.flight.next.lock().unwrap_or_else(|p| p.into_inner()).1.retain(|(id, ..)| *id != self.id);
    }
}

fn flight() -> &'static InFlight {
    static FLIGHT: std::sync::OnceLock<InFlight> = std::sync::OnceLock::new();
    FLIGHT.get_or_init(InFlight::default)
}

/// Start listing for `query`; return at once. `deliver` gets the rows from the thread when (and if)
/// they are ready, nothing sooner, and an empty list if the folder may not be listed.
pub fn start(query: PathQuery, dir: PathBuf, home: Option<PathBuf>, deliver: impl FnOnce(Vec<Row>) + Send + 'static) {
    start_in(flight(), query, dir, home, Mounts::read, deliver);
}

pub(super) fn start_in(
    flight: &'static InFlight,
    query: PathQuery,
    dir: PathBuf,
    home: Option<PathBuf>,
    mounts: impl FnOnce() -> Mounts + Send + 'static,
    deliver: impl FnOnce(Vec<Row>) + Send + 'static,
) {
    let Some(ticket) = flight.start(Instant::now()) else { return };
    // The ticket moves into the thread, which is what is stuck if it is.
    let spawned = std::thread::Builder::new().name("terminal-paths".into()).spawn(move || {
        let ticket = ticket;
        let mounts = mounts();
        let rows = files::base_of(&query, &dir, home.as_deref())
            .and_then(|base| resolve_local(&base, &mounts))
            .and_then(|real| {
                let mount = mounts.holder(&real).map(|(point, _)| point.clone())?;
                if ticket.flight.stuck(&mount, Instant::now()) {
                    return None;
                }
                ticket.on(mount);
                Some(files::rows(&query, &real))
            })
            .unwrap_or_default();
        deliver(rows);
    });
    drop(spawned);
}
