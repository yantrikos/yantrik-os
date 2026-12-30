//! `service_kind` and `store_kind` give a word from the fixed list and nothing of the error's own.

use crate::kind::{service_kind, store_kind};

#[test]
fn a_failure_of_the_service_is_one_of_four_words() {
    assert_eq!(service_kind("the call took longer than its limit"), "timed out");
    assert_eq!(service_kind("read timed out"), "timed out");
    assert_eq!(service_kind("the email service did not come up"), "not running");
    assert_eq!(service_kind("Connection refused (os error 111)"), "not running");
    assert_eq!(service_kind("action denied by the gate"), "refused");
    assert_eq!(service_kind("the folder ZZMARKERZZ is odd"), "other");
}

#[test]
fn the_word_never_carries_the_errors_own_words() {
    for e in ["ZZMARKERZZ timed out", "ZZMARKERZZ did not come up", "ZZMARKERZZ denied", "ZZMARKERZZ"] {
        assert!(!service_kind(e).contains("ZZMARKERZZ"));
    }
}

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
