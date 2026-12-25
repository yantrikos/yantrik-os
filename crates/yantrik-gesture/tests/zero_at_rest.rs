//! Gesture mode off: no camera, no worker thread. One test in this file, so no other test's
//! threads are counted.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use yantrik_gesture::service::{LandmarkSource, Mode, Service, Sink};
use yantrik_gesture::{Config, Gesture, Hand};

static OPEN: AtomicUsize = AtomicUsize::new(0);
static CLOSED: AtomicUsize = AtomicUsize::new(0);

struct Camera;
impl LandmarkSource for Camera {
    fn next(&mut self, _: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
        std::thread::sleep(std::time::Duration::from_millis(5));
        Ok(Some((0, vec![])))
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        CLOSED.fetch_add(1, Ordering::SeqCst);
    }
}
struct Nowhere;
impl Sink for Nowhere {
    fn send(&self, _: &Gesture) -> bool {
        true
    }
}

fn threads() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

#[test]
fn off_means_no_camera_and_no_threads() {
    let base = threads();
    let open: yantrik_gesture::service::Opener = Box::new(|_| {
        OPEN.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Camera) as Box<dyn LandmarkSource>)
    });
    let mut svc = Service::new(open, Arc::new(Nowhere), Config::default());

    // Built and idle: nothing opened, nothing started.
    assert_eq!((OPEN.load(Ordering::SeqCst), threads()), (0, base));
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!((OPEN.load(Ordering::SeqCst), threads()), (0, base));

    svc.set_mode(Mode::On);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(svc.is_on());
    assert_eq!(OPEN.load(Ordering::SeqCst), 1);
    assert_eq!(threads(), base + 1);

    svc.set_mode(Mode::Off);
    // Closed before set_mode returned, and the thread is gone.
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
    assert_eq!(threads(), base);
    assert!(!svc.is_on());

    // And again: on, off.
    svc.set_mode(Mode::On);
    std::thread::sleep(std::time::Duration::from_millis(50));
    svc.set_mode(Mode::Off);
    assert_eq!(
        (
            OPEN.load(Ordering::SeqCst),
            CLOSED.load(Ordering::SeqCst),
            threads()
        ),
        (2, 2, base)
    );
}
