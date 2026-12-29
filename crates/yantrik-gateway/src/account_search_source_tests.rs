//! The drawing thread reads what was found and never the vault.

use std::cell::Cell;
use std::time::Instant;

use crate::account_search_source::{Known, FRESH};

#[test]
fn nothing_found_yet_is_no_source_and_a_worker_is_asked_to_find_it() {
    let known = Known::default();
    assert_eq!(known.peek(Instant::now()), (None, true));
}

#[test]
fn peeking_reads_nothing_and_a_refresh_reads_once_and_is_then_known_until_it_is_stale() {
    let known = Known::default();
    let reads = Cell::new(0);
    let read = || {
        reads.set(reads.get() + 1);
        Some("Groq".to_string())
    };
    for _ in 0..5 {
        known.peek(Instant::now());
    }
    assert_eq!(reads.get(), 0, "a peek reads nothing");
    assert_eq!(known.refresh(read), Some(Some("Groq".to_string())));
    assert_eq!(reads.get(), 1);
    assert_eq!(known.peek(Instant::now()), (Some("Groq".to_string()), false));
    assert_eq!(known.peek(Instant::now() + FRESH), (Some("Groq".to_string()), true), "stale: the last name, and a worker is asked to look again");
}

#[test]
fn a_read_that_is_going_on_is_not_started_twice() {
    let known = Known::default();
    let inner = known.refresh(|| {
        assert_eq!(known.peek(Instant::now()), (None, false), "while a worker reads, no other is asked to");
        assert_eq!(known.refresh(|| panic!("read twice")), None);
        None
    });
    assert_eq!(inner, Some(None));
}

#[test]
fn forgetting_makes_it_unknown_at_once() {
    let known = Known::default();
    known.refresh(|| Some("Groq".to_string()));
    known.forget();
    assert_eq!(known.peek(Instant::now()), (None, true));
}
