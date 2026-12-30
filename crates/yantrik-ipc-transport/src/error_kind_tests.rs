//! `service_kind` gives a word from the fixed list and nothing of the error's own.

use crate::error_kind::service_kind;

#[test]
fn a_failure_of_the_service_is_one_of_five_words() {
    assert_eq!(service_kind("the call took longer than its limit"), "timed out");
    assert_eq!(service_kind("read timed out"), "timed out");
    assert_eq!(service_kind("the email service did not come up"), "not running");
    assert_eq!(service_kind("Connection refused (os error 111)"), "not running");
    assert_eq!(service_kind("action denied by the gate"), "refused");
    assert_eq!(service_kind("AUTHENTICATIONFAILED invalid credentials"), "sign-in");
    assert_eq!(service_kind("the folder ZZMARKERZZ is odd"), "other");
}

#[test]
fn the_word_never_carries_the_errors_own_words() {
    for e in ["ZZMARKERZZ timed out", "ZZMARKERZZ did not come up", "ZZMARKERZZ denied", "ZZMARKERZZ"] {
        assert!(!service_kind(e).contains("ZZMARKERZZ"));
    }
}
