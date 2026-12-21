use rusqlite::Connection;

use crate::agenda::tick::Switches;

use super::signal::{Authenticated, Labels, Privacy, Sender, Signal};

pub const NOW: f64 = 1_800_000_000.0;
pub const ON: Switches = Switches { private: false, enabled: true };

pub fn mem() -> Connection {
    let c = Connection::open_in_memory().expect("open");
    super::migrate(&c).expect("migrate");
    c
}

pub fn labels(sender: Sender) -> Labels {
    Labels::outside("mail", Privacy::Private, sender, Authenticated::Unknown, false)
}

/// A mail signal: its identity, and the group it belongs to.
pub fn sig(identity: &str, group: &str) -> Signal {
    Signal {
        namespace: "mail/acct".into(),
        identity: identity.into(),
        kind: "mail.new".into(),
        at: NOW as i64 - 60,
        group_key: group.into(),
        labels: labels(Sender::Stranger),
        needs_review: false,
    }
}

/// Every row of a table as text, in key order, for comparing before and after.
pub fn dump(c: &Connection, table: &str) -> Vec<Vec<String>> {
    let mut st = c.prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2, 3")).expect("prepare");
    let n = st.column_count();
    st.query_map([], |r| {
        (0..n).map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}"))).collect()
    })
    .expect("query")
    .map(|r| r.expect("row"))
    .collect()
}

pub fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).expect("count")
}

pub const TABLES: [&str; 3] = ["signals_taken", "agenda", "agenda_evidence"];

pub fn snapshot(c: &Connection) -> Vec<Vec<Vec<String>>> {
    TABLES.iter().map(|t| dump(c, t)).collect()
}

/// The agenda `source_id` of a group of the test namespace.
pub fn sid(group: &str) -> String {
    super::mail::source_id("mail/acct", group)
}
