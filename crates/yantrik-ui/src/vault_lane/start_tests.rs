//! The vault opened by the key the disk's password made, on the lane's rule about the screen lock (#2065).

use std::time::Duration;

use rusqlite::Connection;
use yantrikdb_core::vault;

use super::tests::{serial, Store, PROMPT};
use super::*;
use crate::vault_unlock::{Op as VaultOp, Outcome};

const DISK_PASSWORD: &str = "the password typed before the start";
const LUKS_UUID: &str = "0f0e1d2c-3b4a-4958-8776-655443322110";

fn disk_key(password: &str) -> yantrik_boot_key::Key {
    yantrik_boot_key::derive(password.as_bytes(), LUKS_UUID)
}

/// What the shell does with one answer of the root helper, as `session_lock::lock_at_start` does: the key goes on only to the
/// start that signs in, and everything else lets go of it.
fn start(conn: &Connection, line: &str, me: &str, signs_in_by_itself: bool, screen_locked: bool) -> (bool, bool) {
    let answer = crate::boot_unlock::parse(line);
    let signs_in = crate::boot_unlock::signs_in(&answer, Some(me));
    let signed_in = signs_in_by_itself || signs_in;
    let key = if signs_in && !signs_in_by_itself { answer.into_key() } else { None };
    let opened = match key {
        Some(key) => run_vault_while(conn, VaultOp::OpenWith(key), &|| screen_locked).outcome.is_some_and(|o| o.opened()),
        None => false,
    };
    (signed_in, opened && vault::is_unlocked())
}

/// A vault in the state a start finds it in.
#[derive(Clone, Copy, Debug)]
enum Vault {
    /// Protected with the account's password and wrapped for its key: the screen was unlocked with it since the update.
    Wrapped,
    /// Protected, never wrapped: the screen was not unlocked with the password since the update or the install.
    NotWrappedYet,
    /// Wrapped, and the passphrase changed on purpose since.
    PassphraseChanged,
    /// A store made on another machine or restored from a backup: its wrapping is for another key.
    Replaced,
    /// Never protected.
    Unprotected,
}

fn vault_in_state(tag: &str, state: Vault) -> (Store, Connection) {
    vault::lock();
    let store = Store::new(tag);
    let conn = store.connect();
    let adopt = |password: &str, key: Option<yantrik_boot_key::Key>| {
        let reply = run_vault_while(&conn, VaultOp::AdoptAndWrap(password.into(), key), &|| false);
        assert!(reply.outcome.as_ref().is_some_and(Outcome::opened), "{state:?}");
    };
    match state {
        Vault::Unprotected => {}
        Vault::NotWrappedYet => adopt(DISK_PASSWORD, None),
        Vault::Wrapped => adopt(DISK_PASSWORD, Some(disk_key(DISK_PASSWORD))),
        Vault::PassphraseChanged => {
            adopt(DISK_PASSWORD, Some(disk_key(DISK_PASSWORD)));
            let changed = run_vault_while(&conn, VaultOp::Rewrap { old: DISK_PASSWORD.into(), new: "a passphrase of its own".into() }, &|| false);
            assert!(matches!(changed.outcome, Some(Outcome::Protected)));
        }
        Vault::Replaced => adopt("a password on another machine", Some(disk_key("a password on another machine"))),
    }
    vault::lock();
    (store, conn)
}

/// The design's table of starts (#2065, "When the vault is open after a start"), one row each, with `consume`'s line handed in.
#[test]
fn the_vault_is_open_after_a_start_only_where_the_table_says() {
    let _g = serial();
    let key = disk_key(DISK_PASSWORD).to_hex();
    let typed = format!("typed pranab {}\n", &*key);
    let another = format!("typed guest {}\n", &*key);
    let second_try = format!("typed pranab {}\n", &*disk_key("the second try").to_hex());
    struct Row<'a> {
        why: &'a str,
        vault: Vault,
        /// What `consume` said.
        line: &'a str,
        /// The start signs in by itself (declared open, or an account without a password): the key is let go of.
        by_itself: bool,
        /// The screen is locked before the vault is opened.
        locked: bool,
        /// Signed in, and the vault open.
        want: (bool, bool),
    }
    let row = |why, vault, line, by_itself, locked, want| Row { why, vault, line, by_itself, locked, want };
    let rows = [
        row("password typed, unchanged since the last screen unlock", Vault::Wrapped, &typed[..], false, false, (true, true)),
        row("text prompt instead of plymouth (the shell cannot tell)", Vault::Wrapped, &typed, false, false, (true, true)),
        row("never unlocked with it since the update or install", Vault::NotWrappedYet, &typed, false, false, (true, false)),
        row("account password changed, disk still has the old one: no", Vault::Wrapped, "no\n", false, false, (false, false)),
        row("passwd with the same password again: no", Vault::Wrapped, "no\n", false, false, (false, false)),
        row("passphrase changed on purpose", Vault::PassphraseChanged, &typed, false, false, (true, false)),
        row("key file, TPM, network or SSH unlock, another keyslot: no", Vault::Wrapped, "no\n", false, false, (false, false)),
        row("shell restarted later, logged out and in, five minutes passed: no", Vault::Wrapped, "no\n", false, false, (false, false)),
        row("machine declared open at boot", Vault::Wrapped, &typed, true, false, (true, false)),
        row("account without a password", Vault::Wrapped, &typed, true, false, (true, false)),
        row("the key of another account", Vault::Wrapped, &another, false, false, (false, false)),
        row("screen locked before the vault was opened", Vault::Wrapped, &typed, false, true, (true, false)),
        row("swap on an unencrypted device: typed, no key", Vault::Wrapped, "typed pranab\n", false, false, (true, false)),
        row("boot-key missing, failed or too slow: typed, no key", Vault::Wrapped, "typed pranab\n", false, false, (true, false)),
        row("memory.db replaced or restored from a backup", Vault::Replaced, &typed, false, false, (true, false)),
        row("a key made from another password than the one the vault was wrapped for", Vault::Wrapped, &second_try, false, false, (true, false)),
        row("a vault that never had a passphrase", Vault::Unprotected, &typed, false, false, (true, false)),
    ];
    for Row { why, vault: state, line, by_itself, locked, want } in rows {
        let (_store, conn) = vault_in_state("table", state);
        assert_eq!(start(&conn, line, "pranab", by_itself, locked), want, "{why}");
        assert_eq!(vault::is_unlocked(), want.1, "{why}: what the engine holds");
        vault::lock();
    }
    // The mistyped first try: it opens when the vault was wrapped for the second try's key, which is the one handed over.
    let (_store, conn) = {
        vault::lock();
        let store = Store::new("second");
        let conn = store.connect();
        let reply = run_vault_while(&conn, VaultOp::AdoptAndWrap(DISK_PASSWORD.into(), Some(disk_key("the second try"))), &|| false);
        assert!(reply.outcome.is_some_and(|o| o.opened()));
        vault::lock();
        (store, conn)
    };
    assert_eq!(start(&conn, &second_try, "pranab", false, false), (true, true), "the second try's key opens it");
    vault::lock();
}

/// A lock between the request and the opening shuts it, for the start's opening as for every other.
#[test]
fn a_lock_between_the_request_and_the_opening_with_the_key_leaves_the_vault_shut() {
    let _g = serial();
    let (_store, conn) = vault_in_state("key-between", Vault::Wrapped);
    let looks = std::cell::Cell::new(0);
    let reply = run_vault_while(&conn, VaultOp::OpenWith(disk_key(DISK_PASSWORD)), &|| {
        looks.set(looks.get() + 1);
        looks.get() > 1
    });
    assert_eq!(looks.get(), 2, "once before it opens and once after");
    assert!(matches!(reply.outcome, Some(Outcome::Unusable(_))), "the caller is not told it opened");
    assert!(!vault::is_unlocked() && !reply.status.unlocked);

    let reply = run_vault_while(&conn, VaultOp::OpenWith(disk_key(DISK_PASSWORD)), &|| false);
    assert!(matches!(reply.outcome, Some(Outcome::Unlocked)) && vault::is_unlocked(), "never locked: the same call opens");
    vault::lock();
}

/// The password opens the vault, the screen is locked before the wrapping is written: the vault is shut and nothing is written.
#[test]
fn a_lock_between_the_opening_and_the_wrapping_leaves_the_vault_shut_and_unwrapped() {
    let _g = serial();
    let (_store, conn) = vault_in_state("wrap-between", Vault::NotWrappedYet);
    let looks = std::cell::Cell::new(0);
    let reply = run_vault_while(&conn, VaultOp::AdoptAndWrap(DISK_PASSWORD.into(), Some(disk_key(DISK_PASSWORD))), &|| {
        looks.set(looks.get() + 1);
        looks.get() > 2
    });
    assert_eq!(looks.get(), 4, "before it opens, after it, before the wrapping is written, and after");
    assert!(matches!(reply.outcome, Some(Outcome::Unusable(_))));
    assert!(!vault::is_unlocked());
    let wrapped: i64 = conn.query_row("SELECT COUNT(*) FROM vault_security WHERE key = 'dek_wrapped:boot'", [], |r| r.get(0)).unwrap();
    assert_eq!(wrapped, 0, "nothing was written behind the lock");

    // After the wrapping was written, a lock shuts the vault, and the wrapping stays: it opens nothing without the password.
    let looks = std::cell::Cell::new(0);
    let reply = run_vault_while(&conn, VaultOp::AdoptAndWrap(DISK_PASSWORD.into(), Some(disk_key(DISK_PASSWORD))), &|| {
        looks.set(looks.get() + 1);
        looks.get() > 3
    });
    assert!(matches!(reply.outcome, Some(Outcome::Unusable(_))) && !vault::is_unlocked());
    let wrapped: i64 = conn.query_row("SELECT COUNT(*) FROM vault_security WHERE key = 'dek_wrapped:boot'", [], |r| r.get(0)).unwrap();
    assert_eq!(wrapped, 1);
}

/// A new vault: the first screen unlock protects and wraps in one operation, and then the key alone opens it.
#[test]
fn a_new_vault_is_protected_and_wrapped_by_the_first_unlock_and_opens_with_the_key_alone() {
    let _g = serial();
    vault::lock();
    let store = Store::new("new");
    let lane = VaultLane::start(store.path());
    let reply = lane.vault(VaultOp::AdoptAndWrap(DISK_PASSWORD.into(), Some(disk_key(DISK_PASSWORD))), PROMPT).expect("answered");
    assert!(matches!(reply.outcome, Some(Outcome::Protected)));
    vault::lock();
    let reply = lane.vault(VaultOp::OpenWith(disk_key(DISK_PASSWORD)), PROMPT).expect("answered");
    assert!(matches!(reply.outcome, Some(Outcome::Unlocked)) && reply.status.unlocked);
    vault::lock();
}

fn boot_rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM vault_security WHERE key = 'dek_wrapped:boot'", [], |r| r.get(0)).unwrap()
}

/// A screen unlock with the key made from the password, on a vault that is protected and not wrapped yet.
fn unlock(conn: &Connection) -> vault_unlock::Reply {
    run_vault_while(conn, VaultOp::AdoptAndWrap(DISK_PASSWORD.into(), Some(disk_key(DISK_PASSWORD))), &|| false)
}

/// The wrapping is a favour: whatever keeps it from being written, the unlock ends as it does on main, with the vault open, and
/// the next unlock makes the wrapping. `refuse` makes the write impossible and returns what makes it possible again.
/// What makes the write possible again.
type Allow = Box<dyn FnOnce(&Connection)>;

fn the_wrapping_is_refused_the_opening_is_not(tag: &str, refuse: &dyn Fn(&Connection, &Store) -> Allow) {
    let _g = serial();
    let (store, conn) = vault_in_state(tag, Vault::NotWrappedYet);
    let allow = refuse(&conn, &store);
    let reply = unlock(&conn);
    assert!(matches!(reply.outcome, Some(Outcome::Unlocked)), "{tag}: the outcome is the opening's: {:?}", reply.outcome);
    assert!(vault::is_unlocked() && reply.status.unlocked, "{tag}: the vault is open");
    assert_eq!(boot_rows(&conn), 0, "{tag}");
    assert!(conn.is_autocommit(), "{tag}: no transaction is left open");
    allow(&conn);
    vault::lock();
    let reply = unlock(&conn);
    assert!(matches!(reply.outcome, Some(Outcome::Unlocked)) && vault::is_unlocked());
    assert_eq!(boot_rows(&conn), 1, "{tag}: a later unlock makes the wrapping");
    vault::lock();
}

/// Another writer holds the store for longer than this lane waits: main opens the vault here without any write, and so does this.
#[test]
fn another_writer_that_holds_the_store_costs_the_wrapping_and_not_the_opening() {
    the_wrapping_is_refused_the_opening_is_not("busy", &|conn, store| {
        conn.busy_timeout(Duration::from_millis(20)).unwrap();
        let other = store.connect();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        Box::new(move |_| other.execute_batch("ROLLBACK").unwrap())
    });
}

/// The row of the wrapping cannot be written (a trigger that refuses it).
#[test]
fn a_row_that_cannot_be_written_costs_the_wrapping_and_not_the_opening() {
    the_wrapping_is_refused_the_opening_is_not("refused", &|conn, _| {
        conn.execute_batch(
            "CREATE TRIGGER refuse_second_keys BEFORE INSERT ON vault_security WHEN NEW.key LIKE 'dek_wrapped:%' \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
        Box::new(|conn| conn.execute_batch("DROP TRIGGER refuse_second_keys").unwrap())
    });
}

/// The disk is full: the row's page is full and no page may be added.
#[test]
fn a_full_disk_costs_the_wrapping_and_not_the_opening() {
    the_wrapping_is_refused_the_opening_is_not("full", &|conn, _| {
        // The last page of the table is nearly full, so the next row needs a page of its own; none may be added.
        conn.execute("INSERT INTO vault_security (key, value) VALUES ('zz-filler', ?1)", [&"x".repeat(3900)]).unwrap();
        let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
        conn.execute_batch(&format!("PRAGMA max_page_count = {pages}")).unwrap();
        Box::new(|conn| {
            conn.execute_batch("PRAGMA max_page_count = 1000000").unwrap();
        })
    });
}
