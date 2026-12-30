//! The kind of an error, for a log line: a word from a short fixed list, never a word of the error itself (#2174).
//!
//! What a store says about a failure can quote what the person keeps (an address, a subject, a
//! folder). A log line says what failed and of which kind; the text of the error stays out of it at every level.

pub use yantrik_ipc_transport::service_kind;

/// Of which kind is a failure of the store (the database)? One of `busy`, `full`, `other`.
pub fn store_kind(error: &rusqlite::Error) -> &'static str {
    use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked, DiskFull};
    match error {
        rusqlite::Error::SqliteFailure(e, _) => match e.code {
            DatabaseBusy | DatabaseLocked => "busy",
            DiskFull => "full",
            _ => "other",
        },
        _ => "other",
    }
}
