//! Which key the vault has, read so that an error is an error.
//!
//! The engine makes the vault's data key itself, once, however many connections ask first
//! (`vault_encryption` inserts one only where the file has neither a clear key nor a wrapped one), and it
//! refuses a key row it could not read instead of replacing it. This module was the OS's own guard for
//! both, from before the engine did it, when the vault's lane made a second connection to the store. Its
//! tests, run against the engine's `vault_encryption` in place of its own, all passed, so that guard
//! (`ensure` and `encryption`) is gone and every caller asks the engine.
//!
//! What the engine does not give is a protection check that can say "I could not look": its
//! `is_protected` reads that as "protected". [`kept`] is that check, which `vault_unlock` asks before it
//! protects or re-wraps a vault.

use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::Connection;
use yantrikdb_core::YantrikDbError;

/// The key row as it was read. No `Debug`: it may hold the key.
pub enum Kept {
    /// In the clear: a vault without a passphrase.
    Clear([u8; 32]),
    /// Wrapped under a passphrase.
    Wrapped,
    /// Surely none yet.
    None,
}

fn broken(why: impl std::fmt::Display) -> YantrikDbError {
    YantrikDbError::Encryption(format!("the vault's key could not be read: {why}"))
}

/// Which key the vault has, or why that cannot be said. Whoever may make or wrap a key asks here first, and an
/// error ends it.
pub fn kept(conn: &Connection) -> Result<Kept, YantrikDbError> {
    let mut st = conn.prepare("SELECT key, value FROM vault_security WHERE key IN ('vault_dek', 'dek_wrapped')").map_err(broken)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(broken)?;
    let mut found = Kept::None;
    for row in rows {
        let (name, value) = row.map_err(broken)?;
        if name == "dek_wrapped" {
            return Ok(Kept::Wrapped);
        }
        let bytes = STANDARD.decode(&value).map_err(|_| broken("it is not text of a key"))?;
        found = Kept::Clear(bytes.try_into().map_err(|_| broken("it has the wrong length"))?);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        yantrikdb_core::vault::init_tables(&conn);
        conn
    }

    #[test]
    fn a_store_with_no_key_has_none_and_a_clear_key_is_read() {
        let conn = store();
        assert!(matches!(kept(&conn).unwrap(), Kept::None));
        let enc = yantrikdb_core::vault::vault_encryption(&conn).unwrap();
        let sealed = enc.encrypt_string("fake").unwrap();
        let Kept::Clear(key) = kept(&conn).unwrap() else { panic!("the engine made a clear key") };
        assert_eq!(yantrikdb_core::encryption::EncryptionProvider::from_dek(&key).decrypt_string(&sealed).unwrap(), "fake");
    }

    #[test]
    fn a_wrapped_key_wins_over_a_clear_one() {
        let conn = store();
        yantrikdb_core::vault::vault_encryption(&conn).unwrap();
        conn.execute("INSERT INTO vault_security (key, value) VALUES ('dek_wrapped', 'x')", []).unwrap();
        assert!(matches!(kept(&conn).unwrap(), Kept::Wrapped));
    }

    /// A row that is there and cannot be read as a key is an error, never "none yet".
    #[test]
    fn a_key_that_cannot_be_read_is_an_error() {
        for damaged in ["x'00ff'", "'not base64!'", "'c2hvcnQ='"] {
            let conn = store();
            conn.execute(&format!("INSERT INTO vault_security (key, value) VALUES ('vault_dek', {damaged})"), []).unwrap();
            assert!(kept(&conn).is_err(), "{damaged}");
        }
    }

    #[test]
    fn a_store_that_cannot_be_looked_at_is_an_error() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(kept(&conn).is_err(), "no table at all");
    }
}
