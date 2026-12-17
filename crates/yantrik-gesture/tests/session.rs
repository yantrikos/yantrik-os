//! Off must be prompt and final (#1784 review, 2) and the camera's lifetime must be reported as it
//! happened (review, 3): a source that stalls, Off during startup, Off in the middle of a pinch.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yantrik_gesture::service::{
    LandmarkSource, Mode, OpenError, Opener, Service, Sink, Status, Why,
};
use yantrik_gesture::{synth, Config, Gesture, Hand};

#[derive(Debug, PartialEq)]
enum Ev {
    G(String),
    S(Status),
}

#[derive(Default)]
struct Log(Mutex<Vec<Ev>>);
impl Sink for Log {
    fn send(&self, g: &Gesture) -> bool {
        self.0.lock().unwrap().push(Ev::G(g.g.name().into()));
        true
    }
    fn status(&self, s: Status) {
        self.0.lock().unwrap().push(Ev::S(s));
    }
}
impl Log {
    fn take(&self) -> Vec<Ev> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
    fn statuses(&self) -> Vec<Status> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| if let Ev::S(s) = e { Some(*s) } else { None })
            .collect()
    }
}

static CLOSED: AtomicUsize = AtomicUsize::new(0);

/// Waits for a frame that never comes, but wakes for `cancel` (as the camera does).
struct Stalled;
impl LandmarkSource for Stalled {
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
        while !cancel.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(None)
    }
}
impl Drop for Stalled {
    fn drop(&mut self) {
        CLOSED.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_stalled_camera_does_not_hold_off_and_is_closed() {
    let log = Arc::new(Log::default());
    let open: Opener = Box::new(|_| Ok(Box::new(Stalled) as Box<dyn LandmarkSource>));
    let mut svc = Service::new(open, log.clone(), Config::default());
    svc.set_mode(Mode::On);
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    svc.set_mode(Mode::Off);
    assert!(
        t.elapsed() < Duration::from_secs(1),
        "off waited {:?}",
        t.elapsed()
    );
    assert_eq!(CLOSED.load(Ordering::SeqCst), 1);
    assert_eq!(
        log.statuses(),
        vec![Status::Opening, Status::Open, Status::Closed],
        "the light follows the device"
    );
}

#[test]
fn off_during_startup_never_opens_or_reports_open() {
    // The opener is slow (models loading). Off arrives meanwhile: the source it returns is
    // dropped unused, and `open` is never said.
    let log = Arc::new(Log::default());
    let dropped = Arc::new(AtomicBool::new(false));
    let d2 = dropped.clone();
    struct Late(Arc<AtomicBool>);
    impl LandmarkSource for Late {
        fn next(&mut self, _: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
            panic!("a source that was cancelled while starting was read");
        }
    }
    impl Drop for Late {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let open: Opener = Box::new(move |_| {
        std::thread::sleep(Duration::from_millis(300));
        Ok(Box::new(Late(d2.clone())) as Box<dyn LandmarkSource>)
    });
    let mut svc = Service::new(open, log.clone(), Config::default());
    svc.set_mode(Mode::On);
    std::thread::sleep(Duration::from_millis(50));
    svc.set_mode(Mode::Off);
    assert!(dropped.load(Ordering::SeqCst), "the source was kept");
    assert_eq!(log.statuses(), vec![Status::Opening, Status::Closed]);
}

#[test]
fn an_opener_that_sees_cancel_before_the_device_is_not_asked_to_open_it() {
    let log = Arc::new(Log::default());
    let opened = Arc::new(AtomicBool::new(false));
    let o2 = opened.clone();
    let open: Opener = Box::new(move |cancel| {
        if cancel.load(Ordering::SeqCst) {
            return Err(OpenError::new(Why::Cancelled, "off"));
        }
        std::thread::sleep(Duration::from_millis(200)); // models
        if cancel.load(Ordering::SeqCst) {
            return Err(OpenError::new(Why::Cancelled, "off"));
        }
        o2.store(true, Ordering::SeqCst); // the device
        Ok(Box::new(Stalled) as Box<dyn LandmarkSource>)
    });
    let mut svc = Service::new(open, log.clone(), Config::default());
    svc.set_mode(Mode::On);
    std::thread::sleep(Duration::from_millis(30));
    svc.set_mode(Mode::Off);
    assert!(
        !opened.load(Ordering::SeqCst),
        "the camera was opened after Off"
    );
    assert_eq!(
        log.statuses(),
        vec![Status::Opening, Status::Closed],
        "a cancel is not a failure"
    );
}

#[test]
fn failures_are_reported_with_a_reason_then_closed() {
    for why in [Why::Model, Why::Device] {
        let log = Arc::new(Log::default());
        let open: Opener = Box::new(move |_| Err(OpenError::new(why, "detail only for the log")));
        let mut svc = Service::new(open, log.clone(), Config::default());
        svc.set_mode(Mode::On);
        svc.finish();
        assert_eq!(
            log.statuses(),
            vec![Status::Opening, Status::Failed(why), Status::Closed]
        );
    }
    // Unplugged while open.
    struct Dies;
    impl LandmarkSource for Dies {
        fn next(&mut self, _: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
            Err("gone".into())
        }
    }
    let log = Arc::new(Log::default());
    let open: Opener = Box::new(|_| Ok(Box::new(Dies) as Box<dyn LandmarkSource>));
    let mut svc = Service::new(open, log.clone(), Config::default());
    svc.set_mode(Mode::On);
    svc.finish();
    assert_eq!(
        log.statuses(),
        vec![
            Status::Opening,
            Status::Open,
            Status::Failed(Why::Lost),
            Status::Closed
        ]
    );
}

/// Frames come as fast as asked for, with a hand pinching; off lands in the middle of it.
struct Paced(std::vec::IntoIter<yantrik_gesture::stream::Step>);
impl LandmarkSource for Paced {
    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<(u64, Vec<Hand>)>, String> {
        std::thread::sleep(Duration::from_millis(2));
        if cancel.load(Ordering::SeqCst) {
            return Ok(None);
        }
        match self.0.next() {
            None => Ok(None),
            Some(s) => Ok(Some((s.t, s.to_hands()?))),
        }
    }
}

#[test]
fn nothing_is_delivered_after_off_returns() {
    let (_, steps, _) = synth::recorded_set()
        .into_iter()
        .find(|(n, _, _)| n.contains("pinch"))
        .expect("a pinch recording");
    for delay_ms in [20u64, 60, 120, 200, 300] {
        let log = Arc::new(Log::default());
        let st = steps.clone();
        let open: Opener = Box::new(move |_| {
            Ok(Box::new(Paced(st.clone().into_iter())) as Box<dyn LandmarkSource>)
        });
        let mut svc = Service::new(open, log.clone(), Config::default());
        svc.set_mode(Mode::On);
        std::thread::sleep(Duration::from_millis(delay_ms));
        svc.set_mode(Mode::Off);
        let at_off = log.take();
        std::thread::sleep(Duration::from_millis(150));
        let after = log.take();
        assert!(after.is_empty(), "delay {delay_ms}: late events {after:?}");
        // `Closed` is the last thing of the session, and no gesture follows it.
        assert_eq!(at_off.last(), Some(&Ev::S(Status::Closed)), "{at_off:?}");
        let closed_at = at_off
            .iter()
            .position(|e| *e == Ev::S(Status::Closed))
            .unwrap();
        assert!(at_off[closed_at..].iter().all(|e| matches!(e, Ev::S(_))));
    }
}
