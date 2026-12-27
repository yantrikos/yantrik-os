//! The key an event's take-back needs (#1545).
//!
//! `add_event` answers with the event's id and a key only this app can make: a SHA-256 over a secret
//! this app keeps and the id. The shell's `take_back_event` press must bring both back; one that does
//! not, or brings a key for another event, removes nothing. So a take-back is only ever for an event
//! that this app handed a key for, to the caller that made it, however the shell came to hold an id:
//! a helper cannot name an event it did not make, and the shell cannot be told one.
//!
//! The secret is made once, at random, in `<data>/take-back-secret` (`0600`, in the app's own
//! folder), so a key survives the app restarting. Without one (tests, an unwritable folder) a secret
//! lives for the process only, and a key from before a restart no longer opens anything.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Mutex;

static SECRET: Mutex<Option<String>> = Mutex::new(None);

fn random() -> String {
    let mut bytes = [0u8; 32];
    match std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
        Ok(()) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
        Err(_) => String::new(),
    }
}

/// The secret kept in `dir`, or a new one made and kept there (`0600`). `None` when the folder cannot hold it.
fn kept_in(dir: &Path) -> Option<String> {
    let file = dir.join("take-back-secret");
    let kept = std::fs::read_to_string(&file).ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 64);
    let secret = kept.or_else(|| {
        let made = random();
        let stored = std::fs::create_dir_all(dir).is_ok()
            && std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&file).and_then(|mut f| f.write_all(made.as_bytes())).is_ok();
        (stored && made.len() == 64).then_some(made)
    })?;
    let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
    Some(secret)
}

/// Use the secret in `dir`; a folder that cannot hold one leaves the process's own.
#[cfg_attr(test, allow(dead_code))]
pub fn init(dir: &Path) {
    if let Some(secret) = kept_in(dir) {
        *SECRET.lock().unwrap_or_else(|e| e.into_inner()) = Some(secret);
    }
}

fn secret() -> Option<String> {
    let mut held = SECRET.lock().unwrap_or_else(|e| e.into_inner());
    if held.is_none() {
        *held = Some(random()).filter(|s| s.len() == 64);
    }
    held.clone()
}

/// The key for event `id`; empty when there is no source of randomness (then nothing opens).
pub fn mint(id: &str) -> String {
    let Some(secret) = secret() else { return String::new() };
    Sha256::digest(format!("{secret}:take-back:{id}").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh, unguessable id for one correction (#2031); `None` when there is no source of randomness.
pub fn fresh_id() -> Option<String> {
    let bytes = random();
    (bytes.len() == 64).then(|| bytes[..32].to_string())
}

/// Whether `key` is the key this app made for `id`.
pub fn opens(id: &str, key: &str) -> bool {
    let want = mint(id);
    // Every byte is compared: how soon a wrong key differs says nothing.
    !want.is_empty() && want.len() == key.len() && want.bytes().zip(key.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_opens_its_own_event_only() {
        let (a, b) = (mint("ev-1"), mint("ev-2"));
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(opens("ev-1", &a));
        assert!(!opens("ev-1", &b), "another event's key");
        assert!(!opens("ev-1", ""), "no key");
        assert!(!opens("ev-1", &a.to_uppercase()), "not the same text");
        assert!(!opens("ev-1", &a[..63]));
    }

    #[test]
    fn the_secret_is_kept_private_and_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("yantrik-calendar-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = kept_in(&dir).unwrap();
        assert_eq!(std::fs::metadata(dir.join("take-back-secret")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(kept_in(&dir).unwrap(), first, "the same secret is read again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
