//! The kind of a failure of a service, for a log line: a word from a short fixed list, never a word of the error itself (#2174).
//!
//! What a service says about a failure can quote what the person keeps (an address, a subject, a folder). A log line says
//! what failed and of which kind; the text stays out of it at every level.

/// Of which kind is a failure of the service (the mail service, or the way to it)? One of `timed out`,
/// `not running`, `sign-in` (a refused password), `refused`, `other`.
pub fn service_kind(error: &str) -> &'static str {
    let e = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    if has(&["timed out", "timeout", "longer than its limit", "would block", "temporarily unavailable"]) {
        "timed out"
    } else if has(&["did not come up", "could not start", "could not ask the desktop", "not running", "no such file", "connection refused", "could not connect", "broken pipe"]) {
        "not running"
    } else if has(&["authentication", "auth failed", "login failed", "invalid credentials", "bad credentials", "wrong password", "unauthorized", "not authenticated"]) {
        "sign-in"
    } else if has(&["refused", "denied", "not allowed", "not permitted", "forbidden", "grant"]) {
        "refused"
    } else {
        "other"
    }
}
