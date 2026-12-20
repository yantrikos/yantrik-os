//! The adapter contract (design 4.1). An adapter lives where its account lives, keeps its own
//! cursor, index and pending signals, and only reads. There is no method that acts.

use yantrik_brain::ingest::Signal;

/// Why a call failed. Its text is for a debug log at most: it may carry what the system said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// What an adapter says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    pub system: String,
    /// The person's switch for this adapter. Off: nothing is read and nothing is pending.
    pub enabled: bool,
}

/// What one `sync` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Synced {
    /// The adapter read its system (false: it was off, or the switch moved during the read).
    pub ran: bool,
    /// More is waiting on the system than one sync reads.
    pub more: bool,
    pub new_signals: usize,
}

/// One batch of pending signals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pending {
    pub signals: Vec<Signal>,
    /// Items the adapter holds that it could not read. They are neither offered nor acknowledged.
    pub unreadable: usize,
}

/// An identity is unique within one adapter, across all its accounts: `ack` names identities
/// without a namespace.
pub trait Adapter {
    fn describe(&self) -> Result<Described>;
    /// Reads the outside system; the adapter commits its cursor, index and pending signals together.
    fn sync(&self) -> Result<Synced>;
    /// A bounded batch of signals not yet acknowledged, oldest first. Asking twice returns the
    /// same signals.
    fn pending(&self, limit: usize) -> Result<Pending>;
    /// Settles exactly those identities, and nothing else. Returns how many it settled; naming
    /// one already settled settles nothing and is no error.
    fn ack(&self, identities: &[String]) -> Result<usize>;
}
