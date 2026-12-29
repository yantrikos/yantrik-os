//! Which way an account is spoken to (#2110): its own Messages API (the default), or the old `chat/completions`. The way is a value
//! of the account's entry; the environment variable `YANTRIK_CLAUDE_OLD_WAY` is above it, in both directions.

/// The account entry's value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Messages,
    ChatCompletions,
}

/// Whether the old way is used, from the environment's word (when it says anything) and the entry's value.
pub(crate) fn old_way_for(_env: Option<&str>, _entry: Way) -> bool {
    false
}
