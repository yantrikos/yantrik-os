//! Making the service show what is wanted, with one idempotent call (#1828, round 3).
//!
//! The call is `NOTICE_MAIL { kind: "set", cards, more }`, always the whole set. The service makes the mail
//! cards showing equal to it and answers with the ids it now holds. [`Courier`] decides, from the answer alone,
//! whether the service has what is wanted: it sends when the set differs from what the service **last
//! confirmed**, and once after every start. A lost call, a dead service, a restart, a midnight and a clock set
//! back all end the same way: the next turn sends the set again. Nothing is queued and nothing counts up.
//!
//! **Off is the empty set,** owed until the service confirms it ([`Owed`]): a marker file beside the switch's
//! state file, written before the first card is asked for and removed when the empty set is confirmed, so a
//! restart in between still takes the cards away.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::wanted::{Card, More, Wanted};

/// What the shell knows of the service's last answer.
#[derive(Debug, Default)]
pub struct Courier {
    /// The ids the service last confirmed it holds. `None` after every start: it is sent once.
    confirmed: Option<Vec<String>>,
}

impl Courier {
    pub const fn new() -> Courier {
        Courier { confirmed: None }
    }

    /// The service has not confirmed `want`: send it.
    pub fn due(&self, want: &Wanted) -> bool {
        self.confirmed.as_deref() != Some(want.ids().as_slice())
    }

    /// The service answered a send of `want` with `answer`. True if it holds exactly what was wanted (then it
    /// is not sent again until something changes); anything else leaves it due.
    pub fn answered(&mut self, want: &Wanted, answer: &Result<Value, String>) -> bool {
        let held: Option<Vec<String>> = answer.as_ref().ok().filter(|v| v["complete"] == true).and_then(|v| {
            let mut ids: Vec<String> = v["held"].as_array()?.iter().map(|i| i.as_str().map(str::to_string)).collect::<Option<_>>()?;
            ids.sort();
            Some(ids)
        });
        let ok = held.as_deref() == Some(want.ids().as_slice());
        self.confirmed = ok.then(|| want.ids());
        ok
    }

    /// Start again: the next turn sends the set.
    pub fn forget(&mut self) {
        self.confirmed = None;
    }
}

/// The parameters of the call: the whole set.
pub fn params(want: &Wanted) -> Value {
    let card = |c: &Card| json!({ "thread": c.thread, "rev": c.rev, "title": c.title, "why": c.why, "interrupt": c.interrupt });
    let more = |m: &More| json!({ "rev": m.rev, "title": m.title, "body": m.body });
    json!({ "kind": "set", "cards": want.cards.iter().map(card).collect::<Vec<_>>(), "more": want.more.as_ref().map(more) })
}

/// Whether cards of mail may be showing: a marker file, written before a card is asked for and removed once the
/// service has confirmed the empty set.
#[derive(Clone, Debug)]
pub struct Owed {
    path: PathBuf,
}

impl Owed {
    pub fn new(path: &Path) -> Owed {
        Owed { path: path.to_path_buf() }
    }

    /// The marker beside the switch's state file.
    pub fn beside(state: &Path) -> Owed {
        Owed::new(&state.with_file_name("mail_cards_owed"))
    }

    /// Cards may be showing (or the file cannot be read: then they are owed, never forgotten).
    pub fn is_owed(&self) -> bool {
        !matches!(std::fs::metadata(&self.path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    }

    /// Write the marker, whole, to a temporary file and rename it over. False if it could not be written: then
    /// no card is asked for.
    pub fn mark(&self) -> bool {
        if self.is_owed() {
            return true;
        }
        let temp = self.path.with_extension("tmp");
        std::fs::write(&temp, b"cards of mail may be showing\n").and_then(|()| std::fs::rename(&temp, &self.path)).is_ok()
    }

    /// The empty set was confirmed.
    pub fn settle(&self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
