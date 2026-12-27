//! The vault, opened by the key the disk's password made (#2065).
//!
//! The password typed before the start opens the disk, and never reaches the desktop. What does
//! reach it, when the initramfs could make it and `consume` hands it over once
//! (`boot_unlock`), is a key derived from that password (`yantrik_boot_key`). The engine can keep the
//! vault's data key wrapped a second time under such a key, beside the passphrase's own wrapping
//! (`yantrikdb_core::vault::{wrap_for, opens_for, unlock_for}`), under the label [`LABEL`]. Two things
//! are done with it here:
//!
//! - [`open_with`], at the start: the vault is opened with the key alone, once, and a failure leaves it
//!   shut. The card asks when a key is needed, as it always has.
//! - [`adopt_and_wrap`], at the screen's unlock and at sign-in, after the account's own check: the
//!   password opens or protects the vault as `vault_unlock::adopt` does, and when it worked and the
//!   second wrapping does not open yet, it is made. Only from there, never from the card (what
//!   opens the vault in the card may be an older password), and never from a PIN.
//!
//! Both run on the vault's lane (`vault_lane`), under its rule about the screen lock. The key is
//! derived before the lane is entered ([`key_for_this_machine`]), only on a machine whose crypttab names
//! Yantrik's keyscript for the root (so the initramfs made one the same way), and is a [`Key`]: not
//! `Clone`, wiped when dropped, and printing nothing.

use std::path::Path;

use rusqlite::Connection;
use yantrik_boot_key::{derive, luks_uuid, Key};
use yantrikdb_core::vault;

use crate::vault_unlock::{self, Outcome};

/// The second wrapping's name in the vault.
const LABEL: &str = "boot";

/// Where the machine's crypttab is.
const CRYPTTAB: &str = "/etc/crypttab";

/// The key the initramfs made from `password` on this machine, or none: not an encrypted machine with Yantrik's keyscript,
/// or nothing typed. Argon2id, a second or so: call it where the vault is already waited for, before entering its lane.
pub fn key_for_this_machine(password: &str) -> Option<Key> {
    key_from(Path::new(CRYPTTAB), password)
}

fn key_from(crypttab: &Path, password: &str) -> Option<Key> {
    if password.is_empty() {
        return None;
    }
    let uuid = luks_uuid(&std::fs::read_to_string(crypttab).ok()?)?;
    Some(derive(password.as_bytes(), &uuid))
}

/// Open the vault with the key alone: what the start does when `consume` handed one over. A vault that has no such wrapping, or
/// one that does not open with this key (a store made elsewhere, a passphrase changed since), stays shut.
pub fn open_with(conn: &Connection, key: &Key) -> Outcome {
    match vault_unlock::protected_for_sure(conn) {
        Ok(true) => {}
        Ok(false) => return Outcome::Unusable("the vault is not protected; there is nothing to open".into()),
        Err(unreadable) => return unreadable,
    }
    match vault::opens_for(conn, LABEL, key.as_bytes()) {
        Ok(true) => {}
        Ok(false) => return Outcome::Wrong,
        Err(e) => return Outcome::Unusable(e.to_string()),
    }
    match vault::unlock_for(conn, LABEL, key.as_bytes()) {
        Ok(_) => Outcome::Unlocked,
        Err(e) => Outcome::Unusable(e.to_string()),
    }
}

/// The password opens or protects the vault as the card's `adopt` does, and nothing more: the outcome, and the message, are that
/// call's. The wrapping that follows is [`wrap_after`]'s, a favour that never changes them.
pub fn adopt_and_wrap(conn: &Connection, password: &str, key: Option<&Key>, locked: &dyn Fn() -> bool) -> Outcome {
    let outcome = vault_unlock::adopt(conn, password);
    wrap_after(conn, &outcome, key, locked);
    outcome
}

/// After an opening: when it opened, the screen is not locked and there is a key, and the second wrapping does not open with it
/// yet, make it, in a write of its own. The screen is looked at again once the write lock is held (it may have been waited for),
/// and the lane looks once more when it is over. A failure of any kind is one log line, without the key, and costs nothing: the
/// vault stays as the opening left it, and the next unlock tries again.
pub fn wrap_after(conn: &Connection, outcome: &Outcome, key: Option<&Key>, locked: &dyn Fn() -> bool) {
    let Some(key) = key.filter(|_| outcome.opened() && !locked()) else { return };
    match vault::opens_for(conn, LABEL, key.as_bytes()) {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => return tracing::warn!(error = %e, "The vault's second key could not be looked at"),
    }
    if let Err(e) = conn.execute_batch("BEGIN IMMEDIATE") {
        return tracing::warn!(error = %e, "The vault could not be made to open at the start now (busy); the next unlock tries again");
    }
    let made = if locked() { Err("the screen was locked".to_string()) } else { vault::wrap_for(conn, LABEL, key.as_bytes()).map_err(|e| e.to_string()) };
    match made.and_then(|()| conn.execute_batch("COMMIT").map_err(|e| e.to_string())) {
        Ok(()) => tracing::info!("The vault now opens at the start with the disk's password"),
        Err(why) => {
            let _ = conn.execute_batch("ROLLBACK");
            tracing::warn!(error = %why, "The vault could not be made to open at the start; the card asks for it");
        }
    }
}

#[cfg(test)]
mod tests;
