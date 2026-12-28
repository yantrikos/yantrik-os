//! The key the disk's password makes for the vault (#2065).
//!
//! The password a person types before the start opens the disk, and never reaches the desktop. This
//! is the one derivation that turns it, in the initramfs, into a key the desktop may be handed once
//! (`deploy/yantrik-os/boot-unlock/consume`) and that opens the vault's second wrapping
//! (`yantrikdb_core::vault::unlock_for`). The initramfs program and the shell both call [`derive`],
//! so the two cannot come to different keys.
//!
//! `K = Argon2id(typed, salt, 64 MiB, 3 passes, 1 lane, 32 bytes)`, where `salt` is the first 16
//! bytes of SHA-256(`yantrik boot vault v1` followed by the LUKS UUID, as text, with nothing between).
//! The vault's own derivation uses 19 MiB and 2 passes: a guess at this key costs more than one at
//! the vault's passphrase.

use std::fmt;

mod crypttab;
pub use crypttab::luks_uuid;

use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};

/// Memory, in KiB.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;
/// What goes before the LUKS UUID in the salt.
const SALT_LABEL: &[u8] = b"yantrik boot vault v1";
const SALT_LEN: usize = 16;

/// The key's length in bytes.
pub const LEN: usize = 32;

/// 32 bytes made from what was typed. Wiped when dropped; not `Clone`; says nothing of itself.
pub struct Key(Box<[u8; LEN]>);

/// The key for `typed`, exactly as it was typed (no line end added or taken off), on the disk with
/// this LUKS UUID.
pub fn derive(typed: &[u8], luks_uuid: &str) -> Key {
    let mut salt = [0u8; SALT_LEN];
    let digest = Sha256::new().chain_update(SALT_LABEL).chain_update(luks_uuid.as_bytes()).finalize();
    salt.copy_from_slice(&digest[..SALT_LEN]);

    let params = Params::new(MEMORY_KIB, PASSES, LANES, Some(LEN)).expect("fixed parameters in range");
    let mut key = Key::zeros();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(typed, &salt, &mut *key.0)
        .expect("a password and a salt of any length, and an output of 32 bytes");
    key
}

impl Key {
    /// The key's one place: made on the heap and never copied out, so moving a `Key` moves a pointer and leaves nothing behind.
    fn zeros() -> Key {
        Key(Box::new([0; LEN]))
    }

    fn erase(&mut self) {
        wipe(&mut *self.0);
    }

    pub fn as_bytes(&self) -> &[u8; LEN] {
        &self.0
    }

    /// The line `consume` sends: exactly 64 lower-case hex digits.
    pub fn to_hex(&self) -> Hex {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let mut hex = Hex(Box::new([0; LEN * 2]));
        for (pair, b) in hex.0.chunks_exact_mut(2).zip(self.0.iter()) {
            pair[0] = DIGITS[usize::from(b >> 4)];
            pair[1] = DIGITS[usize::from(b & 15)];
        }
        hex
    }

    /// The key from `consume`'s line: exactly 64 lower-case hex digits, nothing else.
    pub fn from_hex(hex: &str) -> Option<Key> {
        let digits = hex.as_bytes();
        if digits.len() != LEN * 2 {
            return None;
        }
        let value = |d: u8| match d {
            b'0'..=b'9' => Some(d - b'0'),
            b'a'..=b'f' => Some(d - b'a' + 10),
            _ => None,
        };
        let mut key = Key::zeros();
        for (byte, pair) in key.0.iter_mut().zip(digits.chunks_exact(2)) {
            *byte = value(pair[0])? << 4 | value(pair[1])?;
        }
        Some(key)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        self.erase();
    }
}

/// A key's 64 hex digits: text that wipes itself when dropped, and prints nothing of itself. It is a `str` to read.
pub struct Hex(Box<[u8; LEN * 2]>);

impl std::ops::Deref for Hex {
    type Target = str;
    fn deref(&self) -> &str {
        std::str::from_utf8(&*self.0).expect("the digits are ASCII")
    }
}

impl fmt::Debug for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hex(..)")
    }
}

impl PartialEq<str> for Hex {
    fn eq(&self, other: &str) -> bool {
        **self == *other
    }
}

impl PartialEq<&str> for Hex {
    fn eq(&self, other: &&str) -> bool {
        **self == **other
    }
}

impl PartialEq for Hex {
    fn eq(&self, other: &Hex) -> bool {
        *self.0 == *other.0
    }
}

impl Drop for Hex {
    fn drop(&mut self) {
        wipe(&mut *self.0);
    }
}

/// Overwrite `bytes` with zeros, in a way the compiler does not take for a dead write: for the buffer a key (or the line that
/// carried it) was read into.
pub fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned place.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests;
