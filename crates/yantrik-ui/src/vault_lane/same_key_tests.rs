//! Two connections that make the vault's data key at the same time end with one key (#2065). The engine's own guard
//! (`vault_encryption`, one atomic statement, a key it cannot read is an error) replaced ours; this stays so that a pin that moves
//! cannot lose it unseen.

use std::sync::{Arc, Barrier};

use yantrikdb_core::vault;

use super::tests::{serial, Store};

#[test]
fn two_connections_making_the_key_at_once_end_with_one_key_and_read_each_others_entries() {
    let _g = serial();
    for round in 0..10 {
        vault::lock();
        let store = Store::new(&format!("same-key-{round}"));
        let (a, b) = (store.connect(), store.connect());
        let start = Arc::new(Barrier::new(2));
        let make = |conn: rusqlite::Connection, name: &'static str, start: Arc<Barrier>| {
            std::thread::spawn(move || {
                start.wait();
                let enc = vault::vault_encryption(&conn).expect("a key is made, or the one made meanwhile is read");
                vault::store(&conn, &enc, name, "u", name, None, None, None).expect("stored");
                conn
            })
        };
        let (ta, tb) = (make(a, "from-a.example", start.clone()), make(b, "from-b.example", start));
        let (a, b) = (ta.join().unwrap(), tb.join().unwrap());

        let keys: i64 = a.query_row("SELECT COUNT(*) FROM vault_security WHERE key = 'vault_dek'", [], |r| r.get(0)).unwrap();
        assert_eq!(keys, 1, "round {round}: one data key in the store");
        for (reader, other) in [(&a, "from-b.example"), (&b, "from-a.example")] {
            let enc = vault::vault_encryption(reader).expect("the key is read");
            let seen = vault::get(reader, &enc, other).expect("readable").first().map(|e| e.password.clone());
            assert_eq!(seen.as_deref(), Some(other), "round {round}: what the other wrote opens with this connection's key");
        }
        vault::lock();
    }
}
