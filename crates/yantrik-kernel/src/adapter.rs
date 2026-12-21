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

/// How an account's mail server is vouched for, from an allow-list of profile names this build
/// knows. Any other name is `Other`: the name itself is never kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vouch {
    Hostinger,
    Other,
    None,
}

impl Vouch {
    pub fn word(self) -> &'static str {
        match self {
            Vouch::Hostinger => "hostinger",
            Vouch::Other => "other",
            Vouch::None => "none",
        }
    }
}

/// What an adapter says about itself. Beyond `system` and `enabled` it holds only what is safe to
/// show: counts, a time, one bool and allow-listed words. No account id, address or error text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    pub system: String,
    /// The person's switch for this adapter. Off: nothing is read and nothing is pending.
    pub enabled: bool,
    /// How many accounts the adapter reads.
    pub accounts: usize,
    /// The newest `last_sync` of any account (unix seconds).
    pub last_sync: Option<i64>,
    /// Some account's last sync ended in an error.
    pub trouble: bool,
    /// For each account, how its server is vouched for.
    pub vouching: Vec<Vouch>,
}

impl Described {
    /// An answer that says only whether the adapter is on.
    pub fn bare(system: &str, enabled: bool) -> Self {
        Described { system: system.to_string(), enabled, accounts: 0, last_sync: None, trouble: false, vouching: Vec::new() }
    }
}

/// What a `sync` answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncState {
    /// The adapter read its system.
    #[default]
    Read,
    /// The adapter is switched off: nothing was read.
    Off,
    /// The service restarted under the call: nothing was read, and the switch is as it was.
    Restarted,
}

/// What one `sync` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Synced {
    pub state: SyncState,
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
