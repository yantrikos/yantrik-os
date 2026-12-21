//! What an adapter hands the ingestion. Nothing here is free text from outside: no subject, no
//! address, no message id. `group_key` is an opaque hash the adapter made; the ingestion never
//! reads it as text and never shows it.

use serde::{Deserialize, Serialize};

/// Who the signal says it is from, as the adapter judged it. A label, never a permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sender {
    Known,
    Stranger,
    Own,
}

/// What the outside system's own server said about the sender check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Authenticated {
    Pass,
    Fail,
    Unknown,
}

/// How private what the signal stands for is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Privacy {
    /// The person's own correspondence: no model sees it without a sharing rule saying so.
    Private,
    Shared,
}

/// The labels stamped on a signal when it is taken. Built only by [`Labels::outside`], so none is
/// ever trusted: there is no way to read one in, and the flag has no public field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Labels {
    /// The system it came from ("mail").
    pub source: String,
    /// True for everything from an outside system; [`Labels::outside`] always sets it.
    untrusted: bool,
    pub privacy: Privacy,
    pub sender: Sender,
    pub authenticated: Authenticated,
    /// Mailing-list mail.
    pub list: bool,
}

impl Labels {
    /// Always true for a label made by [`Labels::outside`].
    pub fn untrusted(&self) -> bool {
        self.untrusted
    }

    /// The labels of a signal from an outside system: untrusted, always.
    pub fn outside(source: &str, privacy: Privacy, sender: Sender, authenticated: Authenticated, list: bool) -> Self {
        Labels { source: source.to_string(), untrusted: true, privacy, sender, authenticated, list }
    }
}

/// One thing that happened in an outside system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signal {
    /// The adapter and account instance it came from: identities never collide across them.
    pub namespace: String,
    /// The outside system's own stable identity for the thing (the server's, not the sender's).
    /// Unique within one adapter, across all its accounts: `take` returns it and `ack` names it
    /// without the namespace, so two signals of one adapter never share one under two namespaces.
    pub identity: String,
    /// What happened, e.g. `mail.new`.
    pub kind: String,
    /// Unix seconds, as the system says.
    pub at: i64,
    /// An opaque hash the adapter made: signals with one key are one entry in the agenda.
    pub group_key: String,
    pub labels: Labels,
    /// The adapter could not match this one for sure: show it to the person, start nothing.
    pub needs_review: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agenda::tick::Switches;

    /// Only here, inside the module, can a trusted label be written; `take` refuses it anyway.
    #[test]
    fn take_refuses_a_signal_that_is_not_marked_untrusted() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        let mut labels = Labels::outside("mail", Privacy::Private, Sender::Known, Authenticated::Pass, false);
        assert!(labels.untrusted());
        labels.untrusted = false;
        let s = Signal {
            namespace: "n".into(), identity: "i".into(), kind: "mail.new".into(), at: 1,
            group_key: "g".into(), labels, needs_review: false,
        };
        let on = Switches { private: false, enabled: true };
        assert!(crate::ingest::take(&c, 1.0, on, &[s]).is_err());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM signals_taken", [], |r| r.get(0)).unwrap_or(0);
        assert_eq!(n, 0);
    }
}
