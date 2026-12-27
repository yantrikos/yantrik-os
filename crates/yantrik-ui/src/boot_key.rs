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
use yantrik_boot_key::{derive, Key};
use yantrikdb_core::vault;

use crate::vault_unlock::{self, Outcome};

/// The second wrapping's name in the vault.
const LABEL: &str = "boot";

/// Where the machine's crypttab is.
const CRYPTTAB: &str = "/etc/crypttab";
/// The root's name in crypttab, and the keyscript that asks for its password
/// (`deploy/yantrik-os/boot-unlock/local-bottom`, which reads the same line in the initramfs).
const ROOT: &str = "yantrik-root";
const KEYSCRIPT: &str = "/usr/lib/yantrik/boot-unlock/askpass";

/// The LUKS UUID of the root, when `crypttab` has the one line for it that asks for the key (`none`) by Yantrik's keyscript
/// and names the disk by `UUID=`. In lower case, as `cryptsetup luksUUID` prints it, which is what the initramfs derives with.
pub fn luks_uuid(crypttab: &str) -> Option<String> {
    // The root's lines are those that start with its name and a space, as `local-bottom` greps them; there is to be one.
    let mut lines = crypttab.lines().filter(|l| l.trim_start().strip_prefix(ROOT).is_some_and(|rest| rest.starts_with(char::is_whitespace)));
    let (line, another) = (lines.next()?, lines.next());
    if another.is_some() {
        return None;
    }
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [_, device, key, options, ..] = fields[..] else { return None };
    if key != "none" || !options.split(',').any(|o| o.strip_prefix("keyscript=") == Some(KEYSCRIPT)) {
        return None;
    }
    let uuid = device.strip_prefix("UUID=")?.to_ascii_lowercase();
    canonical_uuid(&uuid).then_some(uuid)
}

/// 8-4-4-4-12 hexadecimal digits.
fn canonical_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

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

/// The password opens or protects the vault as the card's `adopt` does; when that worked, and `key` is there, and the second
/// wrapping does not open with it, it is made. `locked` is looked at between the two: a screen that was locked meanwhile gets no
/// wrapping (the lane shuts what opened). One operation, in the lane's transaction: a wrapping that fails is rolled back by the
/// engine and leaves the opening as it was.
pub fn adopt_and_wrap(conn: &Connection, password: &str, key: Option<&Key>, locked: &dyn Fn() -> bool) -> Outcome {
    let outcome = vault_unlock::adopt(conn, password);
    if let Some(key) = key.filter(|_| outcome.opened() && !locked()) {
        wrap(conn, key);
    }
    outcome
}

fn wrap(conn: &Connection, key: &Key) {
    match vault::opens_for(conn, LABEL, key.as_bytes()) {
        Ok(true) => {}
        Ok(false) => match vault::wrap_for(conn, LABEL, key.as_bytes()) {
            Ok(()) => tracing::info!("The vault now opens at the start with the disk's password"),
            Err(e) => tracing::warn!(error = %e, "The vault could not be made to open at the start; the card asks for it"),
        },
        Err(e) => tracing::warn!(error = %e, "The vault's second key could not be looked at"),
    }
}

#[cfg(test)]
mod tests;
