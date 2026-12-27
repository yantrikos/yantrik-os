//! The key the disk's password made, against the real engine and a real store file.

use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use yantrik_boot_key::{derive, Key};
use yantrikdb_core::vault;

use super::*;
use crate::vault_unlock::{self, Op, Outcome, TEST_SERIAL};

const UUID: &str = "0f0e1d2c-3b4a-4958-8776-655443322110";
const KEYSCRIPT: &str = "/usr/lib/yantrik/boot-unlock/askpass";
const PASSWORD: &str = "correct horse battery staple";

fn serial() -> std::sync::MutexGuard<'static, ()> {
    TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn line(name: &str, device: &str, key: &str, options: &str) -> String {
    format!("{name} {device} {key} {options}\n")
}

fn good() -> String {
    line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,initramfs,keyscript={KEYSCRIPT}"))
}

/// The same lines `local-bottom` and its selftest accept and refuse: the one root line, the key asked for, by this keyscript.
#[test]
fn only_the_one_root_line_with_the_keyscript_names_a_disk() {
    assert_eq!(luks_uuid(&good()).as_deref(), Some(UUID));
    assert_eq!(luks_uuid(&format!("# a comment\n\n{}swap /dev/sda2 /dev/urandom swap\n", good())).as_deref(), Some(UUID));
    assert_eq!(luks_uuid(&format!("  yantrik-root\tUUID={UUID}\tnone\tluks,keyscript={KEYSCRIPT},discard\n")).as_deref(), Some(UUID));
    let shouted = line("yantrik-root", &format!("UUID={}", UUID.to_uppercase()), "none", &format!("luks,keyscript={KEYSCRIPT}"));
    assert_eq!(luks_uuid(&shouted).as_deref(), Some(UUID), "as cryptsetup prints it, in lower case");

    let refused: [(&str, String); 14] = [
        ("empty", String::new()),
        ("a key file beside the keyscript", line("yantrik-root", &format!("UUID={UUID}"), "/etc/keys/root.key", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("another keyscript", line("yantrik-root", &format!("UUID={UUID}"), "none", "luks,keyscript=/lib/cryptsetup/scripts/decrypt_keyctl")),
        ("no keyscript", line("yantrik-root", &format!("UUID={UUID}"), "none", "luks,initramfs")),
        ("a keyscript that only starts like it", line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}2"))),
        ("a keyscript in the name of an option", line("yantrik-root", &format!("UUID={UUID}"), "none", &format!("luks,xkeyscript={KEYSCRIPT}"))),
        ("two root lines", format!("{}{}", good(), good())),
        ("another name", line("yantrik-rooty", &format!("UUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a commented line", format!("# {}", good())),
        ("a device and no UUID", line("yantrik-root", "/dev/sda3", "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a partition's UUID, not the LUKS one", line("yantrik-root", &format!("PARTUUID={UUID}"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("a UUID that is not one", line("yantrik-root", "UUID=0f0e", "none", &format!("luks,keyscript={KEYSCRIPT}"))),
        ("too few fields", "yantrik-root\n".into()),
        ("a UUID with a tail", line("yantrik-root", &format!("UUID={UUID}x"), "none", &format!("luks,keyscript={KEYSCRIPT}"))),
    ];
    for (why, text) in refused {
        assert_eq!(luks_uuid(&text), None, "{why}");
    }
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("yantrik-boot-key-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_key_is_made_only_where_crypttab_allows_it_and_is_the_initramfs_one() {
    let dir = scratch("crypttab");
    let path = dir.join("crypttab");
    assert!(key_from(&path, PASSWORD).is_none(), "no crypttab");
    std::fs::write(&path, line("yantrik-root", &format!("UUID={UUID}"), "none", "luks,initramfs")).unwrap();
    assert!(key_from(&path, PASSWORD).is_none(), "no keyscript");
    std::fs::write(&path, good()).unwrap();
    assert_eq!(key_from(&path, PASSWORD).unwrap().to_hex(), derive(PASSWORD.as_bytes(), UUID).to_hex());
    assert!(key_from(&path, "").is_none(), "nothing typed makes no key");
    let non_ascii = "pässwörd ✓";
    assert_eq!(key_from(&path, non_ascii).unwrap().to_hex(), derive("pässwörd ✓".as_bytes(), UUID).to_hex(), "as typed, bytes of UTF-8");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── The engine's vault, opened and wrapped ──

struct Fixture {
    conn: Connection,
}

impl Fixture {
    fn new() -> Self {
        vault::lock();
        let conn = Connection::open_in_memory().unwrap();
        vault::init_tables(&conn);
        Fixture { conn }
    }

    fn store(&self, password: &str) {
        let enc = vault::vault_encryption(&self.conn).unwrap();
        vault::store(&self.conn, &enc, "kept.example", "u", password, None, None, None).unwrap();
    }

    fn kept(&self) -> Option<String> {
        let enc = vault::vault_encryption(&self.conn).ok()?;
        vault::get(&self.conn, &enc, "kept.example").ok()?.first().map(|e| e.password.clone())
    }

    fn rows(&self) -> i64 {
        self.conn.query_row("SELECT COUNT(*) FROM vault_security WHERE key = 'dek_wrapped:boot'", [], |r| r.get(0)).unwrap()
    }

    fn sealed(&self) -> Option<String> {
        self.conn.query_row("SELECT value FROM vault_security WHERE key = 'dek_wrapped:boot'", [], |r| r.get(0)).ok()
    }

    /// A protected vault holding one entry, wrapped for `key`, and shut.
    fn wrapped_for(key: &Key) -> Self {
        let f = Self::new();
        f.store("kept");
        assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, Some(key), &|| false), Outcome::Protected);
        vault::lock();
        f
    }
}

fn key() -> Key {
    derive(PASSWORD.as_bytes(), UUID)
}

#[test]
fn the_key_opens_the_vault_that_was_wrapped_for_it() {
    let _g = serial();
    let f = Fixture::wrapped_for(&key());
    assert!(!vault::is_unlocked());
    assert_eq!(open_with(&f.conn, &key()), Outcome::Unlocked);
    assert!(vault::is_unlocked());
    assert_eq!(f.kept().as_deref(), Some("kept"), "what was stored is read back");
    vault::lock();
}

#[test]
fn a_wrong_key_opens_nothing_and_says_it_was_wrong() {
    let _g = serial();
    let f = Fixture::wrapped_for(&key());
    for other in [derive(b"another password", UUID), derive(PASSWORD.as_bytes(), "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee")] {
        assert_eq!(open_with(&f.conn, &other), Outcome::Wrong);
        assert!(!vault::is_unlocked());
    }
}

#[test]
fn a_vault_with_no_second_key_stays_shut_and_so_does_one_with_no_passphrase() {
    let _g = serial();
    let f = Fixture::new();
    f.store("kept");
    assert!(matches!(open_with(&f.conn, &key()), Outcome::Unusable(_)), "nothing to open: no passphrase");
    assert_eq!(f.kept().as_deref(), Some("kept"), "and nothing was changed");
    assert_eq!(vault_unlock::adopt(&f.conn, PASSWORD), Outcome::Protected);
    vault::lock();
    assert_eq!(open_with(&f.conn, &key()), Outcome::Wrong, "protected with the password, never wrapped for the key");
    assert!(!vault::is_unlocked());
}

#[test]
fn a_passphrase_changed_on_purpose_leaves_the_key_opening_nothing() {
    let _g = serial();
    let f = Fixture::wrapped_for(&key());
    assert_eq!(vault_unlock::rewrap(&f.conn, PASSWORD, "a passphrase of its own"), Outcome::Protected);
    assert_eq!(f.rows(), 0, "the engine removed it with the old passphrase");
    vault::lock();
    assert_eq!(open_with(&f.conn, &key()), Outcome::Wrong);
    assert!(!vault::is_unlocked());
}

/// An engine that does not know the row changes the passphrase and leaves it: the seal no longer fits.
#[test]
fn a_wrapping_an_older_engine_left_behind_opens_nothing() {
    let _g = serial();
    let f = Fixture::wrapped_for(&key());
    let old = f.sealed().unwrap();
    assert_eq!(vault_unlock::rewrap(&f.conn, PASSWORD, "a passphrase of its own"), Outcome::Protected);
    f.conn.execute("INSERT INTO vault_security (key, value) VALUES ('dek_wrapped:boot', ?1)", [old]).unwrap();
    vault::lock();
    assert_eq!(open_with(&f.conn, &key()), Outcome::Wrong);
}

#[test]
fn a_store_that_was_replaced_is_shut_without_an_error() {
    let _g = serial();
    let f = Fixture::wrapped_for(&key());
    let other = Fixture::wrapped_for(&derive(b"someone else", UUID));
    vault::lock();
    assert_eq!(open_with(&other.conn, &key()), Outcome::Wrong, "a store made on another machine");
    assert!(!vault::is_unlocked());
    drop(f);
}

// ── Making the wrapping ──

#[test]
fn the_first_unlock_protects_a_new_vault_and_wraps_it_in_one_operation() {
    let _g = serial();
    let f = Fixture::new();
    f.store("kept");
    assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, Some(&key()), &|| false), Outcome::Protected);
    assert_eq!(f.rows(), 1);
    assert!(vault::is_unlocked(), "it stays open");
    vault::lock();
    assert_eq!(open_with(&f.conn, &key()), Outcome::Unlocked, "then it opens with the key alone");
    assert_eq!(f.kept().as_deref(), Some("kept"));
    vault::lock();
}

#[test]
fn a_protected_vault_is_wrapped_when_it_opens_with_the_password_and_not_again() {
    let _g = serial();
    let f = Fixture::new();
    f.store("kept");
    assert_eq!(vault_unlock::adopt(&f.conn, PASSWORD), Outcome::Protected);
    vault::lock();
    assert_eq!(f.rows(), 0);

    assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, Some(&key()), &|| false), Outcome::Unlocked);
    assert_eq!(f.rows(), 1);
    let sealed = f.sealed();
    vault::lock();
    assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, Some(&key()), &|| false), Outcome::Unlocked);
    assert_eq!(f.sealed(), sealed, "one that opens is left as it is");
    vault::lock();
}

#[test]
fn the_card_and_a_wrong_password_and_no_key_never_wrap() {
    let _g = serial();
    // The card's own operation is `Op::Adopt`, which has no key to wrap with.
    let f = Fixture::new();
    f.store("kept");
    assert!(vault_unlock::run(&f.conn, Op::Adopt(PASSWORD.into())).outcome.is_some_and(|o| o.opened()));
    vault::lock();
    assert_eq!(f.rows(), 0, "the card opens and protects, it does not wrap");

    // An earlier password opens nothing here, so nothing is wrapped.
    assert_eq!(adopt_and_wrap(&f.conn, "an earlier password", Some(&key()), &|| false), Outcome::Wrong);
    assert_eq!(f.rows(), 0);
    // The right password and no key: opened, not wrapped.
    assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, None, &|| false), Outcome::Unlocked);
    assert_eq!(f.rows(), 0);
    vault::lock();
}

#[test]
fn a_lock_between_the_opening_and_the_wrapping_writes_nothing() {
    let _g = serial();
    let f = Fixture::new();
    f.store("kept");
    let looks = std::cell::Cell::new(0);
    let outcome = adopt_and_wrap(&f.conn, PASSWORD, Some(&key()), &|| {
        looks.set(looks.get() + 1);
        true
    });
    assert_eq!(looks.get(), 1, "looked at once, after the opening");
    assert_eq!(outcome, Outcome::Protected, "what opened is the lane's to shut, and it does");
    assert_eq!(f.rows(), 0);
    vault::lock();
}

/// A wrapping that cannot be written is rolled back by the engine and takes nothing else with it.
#[test]
fn a_wrapping_that_fails_never_undoes_an_opening_that_worked() {
    let _g = serial();
    let f = Fixture::new();
    f.store("kept");
    f.conn
        .execute_batch(
            "CREATE TRIGGER refuse_second_keys BEFORE INSERT ON vault_security WHEN NEW.key LIKE 'dek_wrapped:%' \
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .unwrap();
    f.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(adopt_and_wrap(&f.conn, PASSWORD, Some(&key()), &|| false), Outcome::Protected);
    f.conn.execute_batch("COMMIT").unwrap();
    assert_eq!(f.rows(), 0);
    assert!(vault::is_protected(&f.conn) && vault::is_unlocked(), "protected and open, as without the key");
    assert_eq!(f.kept().as_deref(), Some("kept"));
    vault::lock();
    assert_eq!(vault_unlock::adopt(&f.conn, PASSWORD), Outcome::Unlocked, "the password still opens it");
    vault::lock();
}

// ── The key in no log line, error, Debug or description ──

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_key_is_in_no_log_line_error_or_description() {
    let _g = serial();
    let k = key();
    let hex = k.to_hex();
    let log = Log::default();
    let said = log.clone();
    let subscriber = tracing_subscriber::fmt().with_writer(move || said.clone()).with_ansi(false).with_max_level(tracing::Level::TRACE).finish();
    let mut seen = Vec::new();
    tracing::subscriber::with_default(subscriber, || {
        let f = Fixture::new();
        f.store("kept");
        // Every way in, with the right key, a wrong one, and where a wrapping fails.
        seen.push(adopt_and_wrap(&f.conn, PASSWORD, Some(&k), &|| false).message());
        vault::lock();
        seen.push(open_with(&f.conn, &k).message());
        vault::lock();
        seen.push(open_with(&f.conn, &derive(b"not it", UUID)).message());
        seen.push(adopt_and_wrap(&f.conn, "not it", Some(&k), &|| false).message());
        let plain = Fixture::new();
        seen.push(open_with(&plain.conn, &k).message());
        f.conn.execute("DELETE FROM vault_security WHERE key = 'dek_wrapped:boot'", []).unwrap();
        f.conn
            .execute_batch(
                "CREATE TRIGGER t BEFORE INSERT ON vault_security WHEN NEW.key LIKE 'dek_wrapped:%' BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        seen.push(adopt_and_wrap(&f.conn, PASSWORD, Some(&k), &|| false).message());
        let status = vault_unlock::status(&f.conn);
        seen.push(format!("{status:?} {}", status.to_json()));
        seen.push(format!("{k:?} {:?}", Op::OpenWith(key())));
        seen.push(format!("{:?}", Op::AdoptAndWrap(String::new(), Some(key()))));
    });
    vault::lock();
    let text = String::from_utf8(log.0.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap();
    assert!(!text.is_empty(), "something was logged, so the search means something");
    for said in seen.iter().map(String::as_str).chain([text.as_str()]) {
        for part in [&hex[..], &hex[..16], &hex[48..]] {
            assert!(!said.contains(part), "{said:?}");
        }
    }
}

/// The second wrapping is made from the screen's unlock and the sign-in (`wire::login::adopt_session_password`), after the account's
/// own check, and nowhere else: not by the card (what opens the vault there may be an earlier password), not by a PIN.
#[test]
fn only_the_sign_in_asks_for_a_wrapping() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, hits);
                continue;
            }
            let name = path.to_string_lossy().replace('\\', "/");
            if name.ends_with(".rs") && !name.contains("/tests") && !name.ends_with("_tests.rs") && std::fs::read_to_string(&path).is_ok_and(|code| code.contains("Op::AdoptAndWrap(")) {
                hits.push(name.rsplit("/src/").next().unwrap_or(&name).to_string());
            }
        }
    }
    let mut hits = Vec::new();
    walk(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    hits.sort();
    assert_eq!(hits, ["vault_lane.rs", "vault_unlock.rs", "wire/login.rs"], "who builds or names the operation");
    let login = include_str!("../wire/login.rs");
    let adopt = login.split_once("fn adopt_session_password(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(adopt.contains("key_for_this_machine(password)") && adopt.contains("Op::AdoptAndWrap(password.to_string(), key)"));
    let card = include_str!("../wire/vault.rs");
    assert!(card.contains("Op::Adopt(passphrase)") && !card.contains("AdoptAndWrap") && !card.contains("boot_key"), "the card never wraps");
    let callbacks = include_str!("../wire/callbacks.rs");
    let pin = callbacks.split_once("fn offer_screen_secret_to_vault(").unwrap().1.split_once("\n}\n").unwrap().0;
    assert!(pin.contains("Op::Open(secret)") && !pin.contains("AdoptAndWrap"), "a PIN never wraps");
}
