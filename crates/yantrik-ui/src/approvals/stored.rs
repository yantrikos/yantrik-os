//! A read of what the store holds for one request, for a handler that must check that the card
//! the person pressed is the card it would have raised (`control_door`, #1448). Reads only.

use super::{clip_at_word, locked, Store, EXPLAINED_CHARS};

/// What one request was raised for and the sentence its card carries, as the store keeps them.
#[derive(Clone, Debug)]
pub(crate) struct Stored {
    pub app: String,
    pub action: String,
    pub args: serde_json::Value,
    pub explained: String,
}

/// A sentence as the store keeps it: the shell's sanitising, then the store's own cut. The same
/// two functions the request goes through, so a comparison with [`Stored::explained`] is exact.
pub(crate) fn as_stored(sentence: &str) -> String {
    let flat = crate::control_approvals::sanitised_explanation(sentence);
    clip_at_word(flat.trim(), EXPLAINED_CHARS)
}

impl Store {
    pub(crate) fn stored(&self, id: &str) -> Option<Stored> {
        let r = self.records.iter().find(|r| r.id == id)?;
        Some(Stored {
            app: r.app.clone(),
            action: r.action.clone(),
            args: r.args.clone(),
            explained: r.explained.clone(),
        })
    }
}

/// The request `id` in this shell's store, whatever its state (a grant is spent before its handler
/// runs, and the record stays).
pub(crate) fn of(id: &str) -> Option<Stored> {
    locked().stored(id)
}
