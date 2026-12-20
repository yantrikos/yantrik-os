//! Test doubles: an adapter that holds signals in memory and counts what it is asked.

use std::cell::{Cell, RefCell};

use rusqlite::Connection;
use yantrik_brain::agenda::Switches;
use yantrik_brain::ingest::{Authenticated, Labels, Privacy, Sender, Signal};

use crate::adapter::{Adapter, Described, Error, Pending, Result, Synced};

pub const NOW: f64 = 1_800_000_000.0;
pub const ON: Switches = Switches { private: false, enabled: true };

pub fn sig(identity: &str, group: &str) -> Signal {
    Signal {
        namespace: "mail/acct".into(),
        identity: identity.into(),
        kind: "mail.new".into(),
        at: NOW as i64 - 60,
        group_key: group.into(),
        labels: Labels::outside("mail", Privacy::Private, Sender::Stranger, Authenticated::Unknown, false),
        needs_review: false,
    }
}

#[derive(Default)]
pub struct Fake {
    pub held: RefCell<Vec<Signal>>,
    pub enabled: Cell<bool>,
    /// The acknowledgement is lost: `ack` fails and settles nothing.
    pub drop_ack: Cell<bool>,
    /// `ack` answers Ok(0) and settles nothing.
    pub settle_none: Cell<bool>,
    /// `ack` settles at most this many of the identities named (a partial acknowledgement).
    pub settle_at_most: Cell<Option<usize>>,
    /// Items the fake holds that it cannot read (reported, never offered).
    pub unreadable: Cell<usize>,
    pub describes: Cell<usize>,
    pub syncs: Cell<usize>,
    pub pendings: Cell<usize>,
    pub acks: Cell<usize>,
}

impl Fake {
    pub fn holding(signals: Vec<Signal>) -> Self {
        let f = Fake::default();
        f.enabled.set(true);
        *f.held.borrow_mut() = signals;
        f
    }
    pub fn held_identities(&self) -> Vec<String> {
        self.held.borrow().iter().map(|s| s.identity.clone()).collect()
    }
}

impl Adapter for Fake {
    fn describe(&self) -> Result<Described> {
        self.describes.set(self.describes.get() + 1);
        Ok(Described { system: "fake".into(), enabled: self.enabled.get() })
    }
    fn sync(&self) -> Result<Synced> {
        self.syncs.set(self.syncs.get() + 1);
        Ok(Synced { ran: true, more: false, new_signals: 0 })
    }
    fn pending(&self, limit: usize) -> Result<Pending> {
        self.pendings.set(self.pendings.get() + 1);
        Ok(Pending { signals: self.held.borrow().iter().take(limit).cloned().collect(), unreadable: self.unreadable.get() })
    }
    fn ack(&self, identities: &[String]) -> Result<usize> {
        self.acks.set(self.acks.get() + 1);
        if self.drop_ack.get() {
            return Err(Error("the acknowledgement was lost".into()));
        }
        if self.settle_none.get() {
            return Ok(0);
        }
        let mut held = self.held.borrow_mut();
        let before = held.len();
        let mut room = self.settle_at_most.get().unwrap_or(usize::MAX);
        held.retain(|s| {
            if room > 0 && identities.contains(&s.identity) {
                room -= 1;
                false
            } else {
                true
            }
        });
        Ok(before - held.len())
    }
}

/// Every row of every table, as text, in a stable order.
pub fn dump_all(c: &Connection) -> Vec<(String, Vec<Vec<String>>)> {
    let names: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    names
        .into_iter()
        .map(|t| {
            let mut st = c.prepare(&format!("SELECT * FROM {t} ORDER BY 1, 2, 3")).unwrap();
            let n = st.column_count();
            let rows = st
                .query_map([], |r| (0..n).map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}"))).collect())
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            (t, rows)
        })
        .collect()
}

pub fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

pub fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    yantrik_brain::ingest::migrate(&c).unwrap();
    c
}
