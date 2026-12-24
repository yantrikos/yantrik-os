//! The key a note's take-back needs (#1554, as Calendar's for an event, #1545).
//!
//! `new_note` answers with the note's file name and a key only this app can make: a SHA-256 over a secret
//! this app keeps, the file name and **what the note says** (its text and its sidecar). The shell's
//! `take_back_note` press must bring both back; a key for another note, or for the same note after it was
//! edited, opens nothing. So a take-back is only ever for a note this app handed a key for, exactly as Y left
//! it: a note the person has since changed is theirs and is not moved.
//!
//! The secret is made once, at random, in `<data>/take-back-secret` (`0600`, in the app's own
//! folder), so a key survives the app restarting. Without one (tests, an unwritable folder) a secret
//! lives for the process only, and a key from before a restart no longer opens anything.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Mutex;

use crate::note::NoteText;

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

/// What a note says, as one string to key: the text and the sidecar, each hashed.
fn said(content: &NoteText) -> String {
    let h = |s: &str| Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("{}:{}", h(&content.text), h(&content.meta))
}

/// The key for note `id` holding `content`: it opens only while the note still holds exactly that.
pub fn mint_for(id: &str, content: &NoteText) -> String {
    mint(&format!("{id}:{}", said(content)))
}

/// The key for the line `added` that an append put at the end of note `id`, now holding `content`: it opens only for
/// exactly that text, in that note, as it stands (#1931).
pub fn mint_for_line(id: &str, content: &NoteText, added: &str) -> String {
    mint(&format!("{id}:line:{}:{}", said_text(added), said(content)))
}

/// Whether `key` is the key this app made for the line `added` at the end of `id` holding `content`.
pub fn opens_for_line(id: &str, content: &NoteText, added: &str, key: &str) -> bool {
    opens(&format!("{id}:line:{}:{}", said_text(added), said(content)), key)
}

fn said_text(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `key` is the key this app made for `id` holding `content`.
pub fn opens_for(id: &str, content: &NoteText, key: &str) -> bool {
    opens(&format!("{id}:{}", said(content)), key)
}

/// The key for `id`; empty when there is no source of randomness (then nothing opens).
fn mint(id: &str) -> String {
    let Some(secret) = secret() else { return String::new() };
    Sha256::digest(format!("{secret}:take-back:{id}").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `key` is the key this app made for `id`.
fn opens(id: &str, key: &str) -> bool {
    let want = mint(id);
    // Every byte is compared: how soon a wrong key differs says nothing.
    !want.is_empty() && want.len() == key.len() && want.bytes().zip(key.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(text: &str) -> NoteText {
        NoteText { text: text.into(), meta: String::new() }
    }

    #[test]
    fn a_key_opens_its_own_note_as_it_was_left_and_nothing_else() {
        let was = note("# Dentist\n");
        let key = mint_for("note-1.md", &was);
        assert_eq!(key.len(), 64);
        assert!(opens_for("note-1.md", &was, &key));
        assert!(!opens_for("note-2.md", &was, &key), "another note");
        assert!(!opens_for("note-1.md", &note("# Dentist\nmore\n"), &key), "the note was edited since");
        assert!(!opens_for("note-1.md", &NoteText { meta: "tags".into(), ..was.clone() }, &key), "its sidecar changed");
        assert!(!opens_for("note-1.md", &was, ""), "no key");
        assert!(!opens_for("note-1.md", &was, &key.to_uppercase()));
    }

    #[test]
    fn the_secret_is_kept_private_and_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("yantrik-notes-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = kept_in(&dir).unwrap();
        assert_eq!(std::fs::metadata(dir.join("take-back-secret")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(kept_in(&dir).unwrap(), first, "the same secret is read again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
