//! Listing a folder for path rows without ever making typing wait (#1661).
//!
//! `start` returns at once. A thread of its own places the folder by the mount table
//! (`mounts.rs`), lists it only if it is local, and hands the rows to `deliver`, which posts them
//! back to the window as a command; the window uses them only if the typed text is still the text
//! they were made for. No listing is waited for anywhere.
//!
//! A hung mount refuses only itself, from the first key. A listing names its mount before its first
//! call on the path (the mount of the folder as typed, then the mount each link it follows leads
//! to), and at most [`PER_MOUNT_MOST`] listings may be on a mount at once, whatever their age: the
//! third finds the mount taken and is refused at once, and a folder on another mount is unaffected.
//! A separate cap on the threads in flight, named or not, is the last stop.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::mounts::{resolve_local, Mounts};
use super::{files, PathQuery, Row};

/// Listings on one mount at once, at most.
pub const PER_MOUNT_MOST: usize = 2;
/// Listings in flight at once, at most, whether or not they have named their mount.
pub const IN_FLIGHT_MOST: usize = 32;

/// The listings in flight, and the mounts each has named.
#[derive(Default)]
pub struct InFlight {
    state: Mutex<(u64, Vec<(u64, Vec<PathBuf>)>)>,
}

/// One listing in flight; leaving scope ends it.
pub struct Ticket<'a> {
    flight: &'a InFlight,
    id: u64,
}

impl InFlight {
    /// A place for one more listing, or `None` when [`IN_FLIGHT_MOST`] are in flight.
    pub fn start(&self) -> Option<Ticket<'_>> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.1.len() >= IN_FLIGHT_MOST {
            return None;
        }
        state.0 += 1;
        let id = state.0;
        state.1.push((id, Vec::new()));
        Some(Ticket { flight: self, id })
    }

    pub fn count(&self) -> usize {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).1.len()
    }
}

impl Ticket<'_> {
    /// This listing is going to `mount`. `false` when [`PER_MOUNT_MOST`] others are already on it:
    /// then it must not go.
    pub fn on(&self, mount: &Path) -> bool {
        let mut state = self.flight.state.lock().unwrap_or_else(|p| p.into_inner());
        let others = state.1.iter().filter(|(id, mounts)| *id != self.id && mounts.iter().any(|m| m == mount)).count();
        let Some(me) = state.1.iter_mut().find(|(id, _)| *id == self.id) else { return false };
        if me.1.iter().any(|m| m == mount) {
            return true;
        }
        if others >= PER_MOUNT_MOST {
            return false;
        }
        me.1.push(mount.to_path_buf());
        true
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.flight.state.lock().unwrap_or_else(|p| p.into_inner()).1.retain(|(id, _)| *id != self.id);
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
    let Some(ticket) = flight.start() else { return };
    // The ticket moves into the thread, which is what is stuck if it is.
    let spawned = std::thread::Builder::new().name("terminal-paths".into()).spawn(move || {
        let ticket = ticket;
        let mounts = mounts();
        let rows = files::base_of(&query, &dir, home.as_deref())
            // Named before the first call on the path: the mount of the folder as typed.
            .filter(|base| mounts.holder(base).is_some_and(|(point, _)| ticket.on(point)))
            .and_then(|base| resolve_local(&base, &mounts, &mut |point| ticket.on(point)))
            .map(|real| files::rows(&query, &real))
            .unwrap_or_default();
        deliver(rows);
    });
    drop(spawned);
}
