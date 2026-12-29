//! Which reads of a turn keep its answer on the screen.
//!
//! A turn's marks (`taint_scope`: `email.search`, `vault.read`, ...) are names of what it read, written by the
//! shell where the read happened. The answer is never judged by its words: a turn that read mail says only
//! [`crate::ON_THE_SCREEN`], however the answer is worded.

/// Parts of a read's name that mean mail, a password or vault, a code, or a card's details. A name that
/// holds one keeps the answer off the speaker. Matched on the name, lower case; never on the answer.
const SENSITIVE: &[&str] = &[
    "email", "mail", "inbox", "vault", "secret", "password", "passwd", "credential", "keychain", "otp", "totp", "2fa", "token", "card", "payment", "wallet", "bank",
];

/// Whether this one read keeps the answer of its turn on the screen.
pub fn keeps_on_screen(read: &str) -> bool {
    let name = read.to_ascii_lowercase();
    SENSITIVE.iter().any(|part| name.contains(part))
}

/// Whether any read of the turn does.
pub fn any_keeps_on_screen<S: AsRef<str>>(reads: &[S]) -> bool {
    reads.iter().any(|r| keeps_on_screen(r.as_ref()))
}
