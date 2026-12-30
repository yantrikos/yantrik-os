//! Which way an account is spoken to (#2110): its own Messages API, or the old `chat/completions`. The way is a value
//! of the account's entry (the shell says the old one until the new one was measured with a real key); the environment variable
//! `YANTRIK_CLAUDE_OLD_WAY` is above it, in both directions.

/// The account entry's value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    Messages,
    /// Until the new way was measured with a real key: an account whose entry says nothing is spoken to as before.
    #[default]
    ChatCompletions,
}

/// Whether the old way is used, from the environment's word (when it says anything) and the entry's value.
pub(crate) fn old_way_for(env: Option<&str>, entry: Way) -> bool {
    match env.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "true" | "on" | "yes" | "old") => true,
        Some("0" | "false" | "off" | "no" | "new") => false,
        _ => entry == Way::ChatCompletions,
    }
}
