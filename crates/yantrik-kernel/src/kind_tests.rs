//! `store_kind` gives a word from the fixed list and nothing of the error's own.

use crate::kind::store_kind;

fn failure(code: std::ffi::c_int) -> rusqlite::Error {
    rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), Some("ZZMARKERZZ".into()))
}

#[test]
fn a_failure_of_the_store_is_one_of_three_words() {
    assert_eq!(store_kind(&failure(rusqlite::ffi::SQLITE_BUSY)), "busy");
    assert_eq!(store_kind(&failure(rusqlite::ffi::SQLITE_LOCKED)), "busy");
    assert_eq!(store_kind(&failure(rusqlite::ffi::SQLITE_FULL)), "full");
    assert_eq!(store_kind(&failure(rusqlite::ffi::SQLITE_CORRUPT)), "other");
    assert_eq!(store_kind(&rusqlite::Error::InvalidParameterName("ZZMARKERZZ".into())), "other");
}
