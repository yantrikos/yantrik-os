//! What the watcher was not able to do yet, and must not forget (#1257 review, H1 and L4).
//!
//! A window announces itself once. If the question that would learn it is refused (its
//! connection has used its share, or everyone has used the total), the announcement is not
//! repeated, and without this it would be lost: the dialog stays out of the model until
//! something unrelated lists the windows. So a refused learn is kept, in a slot of the
//! connection's own, the newest announcement winning, and asked again as soon as the connection
//! may be asked. Whoever else fills their slots, an honest application's is its own.
//!
//! The same slots hold a window that took the front before the model knew it: it is made the
//! front once a listing has found it, if nothing has taken or lost the front since and it is not
//! too old (a person who switched windows meanwhile is not switched back).
//!
//! Bounded: at most [`MAX_SLOTS`] connections have one, and the oldest goes first, except that
//! the slot of a connection that has shown it is quick (`light`) is never pushed out for one that
//! has not (#1257 round 5, H-A). Whatever is pushed out, or given up on, is counted
//! ([`Pending::take_lost`]): a window that is not told is said not to be (`completeness`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::screen::Key;

/// Connections that may have a slot at the same time.
pub const MAX_SLOTS: usize = 64;

/// How long a window that took the front waits for a listing to find it. Past this the person
/// has probably moved on, and the listing is not a reason to bring it to the front.
pub const FRONT_MAX_AGE: Duration = Duration::from_secs(3);

/// How long a refused question is kept to be asked again.
pub const ASK_MAX_AGE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
struct Slot {
    key: Key,
    /// Take it as the front once it is known.
    activate: bool,
    /// Ask the window what it is, once its connection may be asked.
    ask: bool,
    /// Its connection was quick and owed next to nothing when this was kept.
    light: bool,
    at: Instant,
}

#[derive(Debug, Default)]
pub struct Pending {
    slots: HashMap<String, Slot>,
    /// Slots that were to ask about a window and were pushed out or given up on, since
    /// [`Pending::take_lost`] was last called.
    lost: u32,
}

impl Pending {
    /// Keep `slot`, in the connection's own place. When the table is full a newcomer pushes out
    /// the oldest slot of a connection that is not light, or, being light itself, the oldest of
    /// all; a newcomer that is not light and finds only light ones is the one not kept.
    fn put(&mut self, slot: Slot) {
        let connection = slot.key.0.clone();
        if self.slots.len() >= MAX_SLOTS && !self.slots.contains_key(&connection) {
            let oldest_of = |light: Option<bool>| self.slots.iter().filter(|(_, s)| light.is_none_or(|l| s.light == l)).min_by_key(|(_, s)| s.at).map(|(name, _)| name.clone());
            match oldest_of(Some(false)).or_else(|| if slot.light { oldest_of(None) } else { None }) {
                Some(victim) => self.drop_slot(&victim),
                None => {
                    self.lost += u32::from(slot.ask);
                    return;
                }
            }
        }
        // Another window of the same connection takes its place: the older one is not told.
        if self.slots.get(&connection).is_some_and(|old| old.ask && (old.key != slot.key || !slot.ask)) {
            self.lost += 1;
        }
        self.slots.insert(connection, slot);
    }

    fn drop_slot(&mut self, connection: &str) {
        if let Some(gone) = self.slots.remove(connection) {
            self.lost += u32::from(gone.ask);
        }
    }

    /// Slots that were to ask about a window and are gone without it, since this was last asked.
    pub fn take_lost(&mut self) -> u32 {
        std::mem::take(&mut self.lost)
    }

    /// A window's question was refused: keep it, and whether it is to take the front. `light`:
    /// its connection has been quick and owes next to nothing.
    pub fn refused(&mut self, key: Key, activate: bool, light: bool, now: Instant) {
        self.put(Slot { key, activate, ask: true, light, at: now });
    }

    /// A window that is not known took the front: take it as the front once a listing finds it.
    pub fn front_when_found(&mut self, key: Key, now: Instant) {
        self.put(Slot { key, activate: true, ask: false, light: false, at: now });
    }

    /// The windows to ask about again, with whether each is to take the front. Those that were
    /// refused too long ago are forgotten.
    pub fn asks_due(&mut self, now: Instant) -> Vec<(Key, bool)> {
        let before = self.slots.len();
        self.slots.retain(|_, s| !s.ask || now.saturating_duration_since(s.at) <= ASK_MAX_AGE);
        self.lost += (before - self.slots.len()) as u32;
        let mut asks: Vec<&Slot> = self.slots.values().filter(|s| s.ask).collect();
        asks.sort_by_key(|s| s.at);
        asks.into_iter().map(|s| (s.key.clone(), s.activate)).collect()
    }

    /// The question was answered, or does not need asking: the slot is empty.
    pub fn answered(&mut self, key: &Key) {
        if self.slots.get(&key.0).is_some_and(|s| s.key == *key) {
            self.slots.remove(&key.0);
        }
    }

    /// The connections with a window waiting to be learned.
    pub fn connections(&self) -> std::collections::HashSet<String> {
        self.slots.iter().filter(|(_, s)| s.ask).map(|(name, _)| name.clone()).collect()
    }

    pub fn is_asking(&self) -> bool {
        self.slots.values().any(|s| s.ask)
    }

    /// A window took the front: whatever was waiting to take it is older, and is not wanted.
    pub fn front_taken(&mut self) {
        self.slots.retain(|_, s| {
            s.activate = false;
            s.ask
        });
    }

    /// `key` is no longer the front: it is not to be made so.
    pub fn deactivated(&mut self, key: &Key) {
        self.slots.retain(|_, s| {
            if s.key == *key {
                s.activate = false;
            }
            s.ask || s.activate
        });
    }

    /// A listing ran. What to make the front now, oldest first so the newest wins: the windows
    /// that were waiting for it and that it found, and are not too old. What waited and was not
    /// found is forgotten; what is to be asked about stays.
    pub fn after_listing(&mut self, now: Instant, known: impl Fn(&Key) -> bool) -> Vec<Key> {
        let mut front: Vec<(Instant, Key)> = Vec::new();
        self.slots.retain(|_, s| {
            let found = known(&s.key);
            if found && s.activate && now.saturating_duration_since(s.at) <= FRONT_MAX_AGE {
                front.push((s.at, s.key.clone()));
            }
            s.ask && !found
        });
        front.sort_by_key(|(at, _)| *at);
        front.into_iter().map(|(_, key)| key).collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
#[path = "pending_tests.rs"]
mod tests;
