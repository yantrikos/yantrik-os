//! Only the newest waiting press matters. Never hold this lock over a load or decode.
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub(super) struct Inbox<T> {
    next: Mutex<Option<T>>,
    wake: Condvar,
}

impl<T> Inbox<T> {
    pub(super) fn new() -> Self {
        Self {
            next: Mutex::new(None),
            wake: Condvar::new(),
        }
    }

    pub(super) fn replace(&self, item: T, valid: impl FnOnce() -> bool) -> bool {
        let mut slot = self.next.lock().unwrap_or_else(|e| e.into_inner());
        if !valid() {
            return false;
        }
        *slot = Some(item);
        self.wake.notify_one();
        true
    }

    pub(super) fn stop(&self) {
        let mut slot = self.next.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
        self.wake.notify_one();
    }

    pub(super) fn take(&self, timeout: Option<Duration>) -> Option<T> {
        let slot = self.next.lock().unwrap_or_else(|e| e.into_inner());
        let idle = |slot: &mut Option<T>| slot.is_none() && !super::ending();
        let mut slot = match timeout {
            Some(t) => {
                self.wake
                    .wait_timeout_while(slot, t, idle)
                    .unwrap_or_else(|e| e.into_inner())
                    .0
            }
            None => self
                .wake
                .wait_while(slot, idle)
                .unwrap_or_else(|e| e.into_inner()),
        };
        slot.take()
    }
}

#[test]
fn third_press_replaces_cancelled_waiter_during_first_load() {
    let queue = Inbox::new();
    assert!(queue.replace(1, || true));
    assert_eq!(queue.take(None), Some(1));
    assert!(queue.replace(2, || true));
    assert!(queue.replace(3, || true));
    assert!(!queue.replace(2, || false));
    assert_eq!(queue.take(None), Some(3));
    assert_eq!(queue.take(Some(Duration::ZERO)), None);
}
