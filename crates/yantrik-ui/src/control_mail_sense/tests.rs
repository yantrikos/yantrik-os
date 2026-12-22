//! The switch over a fake store, service and clock: no network, no real service.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use yantrik_ipc_transport::always_asked::always_asked;
use yantrik_ipc_transport::gate::{always_asks, decide, Authority, Mode};

use super::*;

/// What was done, in order.
type Log = Arc<Mutex<Vec<String>>>;

/// The mirror's file: what the next start reads.
struct File {
    file: Arc<Mutex<Switch>>,
    log: Log,
    /// A write of one of these fails (the file keeps what it had).
    fail: Arc<Mutex<Vec<Switch>>>,
    cleanup: Arc<Mutex<Cleanup>>,
    /// Saving the cleanup's intent fails.
    cleanup_fails: Arc<AtomicBool>,
    /// The settings cannot be read (corrupt file, a read error, a word this code does not know).
    unreadable: Arc<AtomicBool>,
}

impl Store for File {
    fn read(&self) -> Switch {
        *self.file.lock().unwrap()
    }
    fn write(&self, s: Switch) -> Result<(), String> {
        self.log.lock().unwrap().push(format!("mirror:{}", s.word()));
        if self.fail.lock().unwrap().contains(&s) {
            return Err("not saved".into());
        }
        *self.file.lock().unwrap() = s;
        Ok(())
    }
    fn cleanup(&self) -> Cleanup {
        *self.cleanup.lock().unwrap()
    }
    fn set_cleanup(&self, c: Cleanup) -> Result<(), String> {
        if self.cleanup_fails.load(Ordering::SeqCst) {
            return Err("not saved".into());
        }
        *self.cleanup.lock().unwrap() = c;
        Ok(())
    }
    /// One write: both change or neither does.
    fn write_off_pending(&self) -> Result<(), String> {
        self.log.lock().unwrap().push("mirror:off".into());
        if self.fail.lock().unwrap().contains(&Switch::Off) || self.cleanup_fails.load(Ordering::SeqCst) {
            return Err("not saved".into());
        }
        *self.file.lock().unwrap() = Switch::Off;
        *self.cleanup.lock().unwrap() = Cleanup::Pending;
        Ok(())
    }
    fn readable(&self) -> bool {
        !self.unreadable.load(Ordering::SeqCst)
    }
}

/// The companion worker: what it was asked, in order with the service's `forget()`, and how it answers.
struct Wk {
    order: Log,
    calls: Arc<AtomicUsize>,
    fails: Arc<AtomicBool>,
    /// What it removes, when it works.
    removes: usize,
    /// While set, the worker has not come to its turn (the call waits).
    held: Arc<AtomicBool>,
}

impl Cleaner for Wk {
    fn run(&self) -> Result<usize, ()> {
        while self.held.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.order.lock().unwrap().push("clean".into());
        if self.fails.load(Ordering::SeqCst) {
            return Err(());
        }
        Ok(self.removes)
    }
}

/// The mail service's switch.
struct Svc {
    enabled: Arc<AtomicBool>,
    log: Log,
    describes: Arc<AtomicUsize>,
    /// The next `set_enabled` takes the change and the reply is lost.
    takes_then_loses: Arc<AtomicBool>,
    /// The next `set_enabled` fails and changes nothing.
    refuses: Arc<AtomicBool>,
    /// `adapter_describe` fails.
    describe_down: Arc<AtomicBool>,
    order: Log,
}

impl Service for Svc {
    fn is_enabled(&self) -> Result<bool, ()> {
        self.log.lock().unwrap().push("describe".into());
        self.describes.fetch_add(1, Ordering::SeqCst);
        if self.describe_down.load(Ordering::SeqCst) {
            return Err(());
        }
        Ok(self.enabled.load(Ordering::SeqCst))
    }
    fn set_enabled(&self, on: bool) -> Result<bool, ()> {
        self.log.lock().unwrap().push(format!("set_enabled:{on}"));
        if self.refuses.swap(false, Ordering::SeqCst) {
            return Err(());
        }
        self.enabled.store(on, Ordering::SeqCst);
        if self.takes_then_loses.swap(false, Ordering::SeqCst) {
            return Err(());
        }
        Ok(on)
    }
    fn forget(&self) {
        self.order.lock().unwrap().push("forget".into());
    }
}

struct Clk {
    running: Arc<AtomicBool>,
    log: Log,
}

impl Hand for Clk {
    fn start(&self) {
        self.log.lock().unwrap().push("clock:start".into());
        self.running.store(true, Ordering::SeqCst);
    }
    fn stop_and_wait(&self) {
        self.log.lock().unwrap().push("clock:stop".into());
        self.running.store(false, Ordering::SeqCst);
    }
    fn stop_if(&self, _epoch: u64) -> bool {
        self.running.swap(false, Ordering::SeqCst)
    }
}

struct FakeMode(Arc<AtomicBool>);

impl Gate for FakeMode {
    fn full_bypass(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The world a machine lives in; `machine()` makes a new process over the same file and service.
struct World {
    file: Arc<Mutex<Switch>>,
    fail: Arc<Mutex<Vec<Switch>>>,
    enabled: Arc<AtomicBool>,
    describes: Arc<AtomicUsize>,
    takes_then_loses: Arc<AtomicBool>,
    refuses: Arc<AtomicBool>,
    describe_down: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    bypass: Arc<AtomicBool>,
    log: Log,
    cleanup: Arc<Mutex<Cleanup>>,
    cleanup_fails: Arc<AtomicBool>,
    unreadable: Arc<AtomicBool>,
    order: Log,
    wk_calls: Arc<AtomicUsize>,
    wk_fails: Arc<AtomicBool>,
    wk_held: Arc<AtomicBool>,
    wk_removes: Arc<AtomicUsize>,
}

impl World {
    fn new(file: Switch, service_on: bool) -> World {
        World {
            file: Arc::new(Mutex::new(file)),
            fail: Arc::new(Mutex::new(Vec::new())),
            enabled: Arc::new(AtomicBool::new(service_on)),
            describes: Arc::new(AtomicUsize::new(0)),
            takes_then_loses: Arc::new(AtomicBool::new(false)),
            refuses: Arc::new(AtomicBool::new(false)),
            describe_down: Arc::new(AtomicBool::new(false)),
            running: Arc::new(AtomicBool::new(false)),
            bypass: Arc::new(AtomicBool::new(false)),
            log: Arc::new(Mutex::new(Vec::new())),
            cleanup: Arc::new(Mutex::new(Cleanup::Done)),
            cleanup_fails: Arc::new(AtomicBool::new(false)),
            unreadable: Arc::new(AtomicBool::new(false)),
            order: Arc::new(Mutex::new(Vec::new())),
            wk_calls: Arc::new(AtomicUsize::new(0)),
            wk_fails: Arc::new(AtomicBool::new(false)),
            wk_held: Arc::new(AtomicBool::new(false)),
            wk_removes: Arc::new(AtomicUsize::new(0)),
        }
    }
    fn cleanup(&self) -> Cleanup {
        *self.cleanup.lock().unwrap()
    }
    fn order(&self) -> Vec<String> {
        self.order.lock().unwrap().clone()
    }
    fn machine(&self) -> Machine {
        self.running.store(false, Ordering::SeqCst);
        Machine::new(
            Box::new(File {
                file: self.file.clone(),
                log: self.log.clone(),
                fail: self.fail.clone(),
                cleanup: self.cleanup.clone(),
                cleanup_fails: self.cleanup_fails.clone(),
                unreadable: self.unreadable.clone(),
            }),
            Box::new(Svc {
                enabled: self.enabled.clone(),
                log: self.log.clone(),
                describes: self.describes.clone(),
                takes_then_loses: self.takes_then_loses.clone(),
                refuses: self.refuses.clone(),
                describe_down: self.describe_down.clone(),
                order: self.order.clone(),
            }),
            Box::new(Clk { running: self.running.clone(), log: self.log.clone() }),
            Box::new(FakeMode(self.bypass.clone())),
            Box::new(Wk {
                order: self.order.clone(),
                calls: self.wk_calls.clone(),
                fails: self.wk_fails.clone(),
                removes: self.wk_removes.load(Ordering::SeqCst),
                held: self.wk_held.clone(),
            }),
        )
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn file(&self) -> Switch {
        *self.file.lock().unwrap()
    }
}

fn authority(mode: &str) -> Authority {
    Authority { ceiling: "dangerous".into(), mode: Mode::named(mode), granted: false, asks_above: None }
}

/// 1. Off means nothing: at start the machine makes no call, starts no clock, and `describe` is the
/// two-field form and reads nothing.
#[test]
fn with_the_mirror_off_nothing_is_called_started_or_read() {
    let w = World::new(Switch::Off, false);
    let m = w.machine();
    m.settle_at_start();
    assert!(w.log().is_empty(), "no call, no write, no clock: {:?}", w.log());
    assert!(!w.running.load(Ordering::SeqCst));
    // Also an empty or unknown word in the settings is off.
    assert_eq!(Switch::parse(""), Switch::Off);
    assert_eq!(Switch::parse("whatever"), Switch::Off);
    let said = status_for(Switch::Off, false, &mail_sense::Stats { accounts: 3, trouble: true, ..Default::default() });
    assert_eq!(said, json!({ "switch": "off", "running": false }));
    // A stop with the mirror off calls nothing either.
    assert_eq!(m.stop(), Ok(Switch::Off));
    assert!(w.log().is_empty());
}

/// 2. The on-action asks in plan, ask, auto and bypass and no rule answers it; full bypass reaches
/// the handler with no card and it is refused with the sentence; a card lets it through.
#[test]
fn allowing_asks_everywhere_and_is_refused_in_full_bypass() {
    let s = allow_spec();
    assert!(always_asked("shell", ALLOW) && always_asks(&s.description));
    assert_eq!(s.permission, "sensitive");
    for mode in ["plan", "ask", "auto", "bypass"] {
        let said = decide(&authority(mode), "shell", ALLOW, "sensitive", &s.description);
        assert!(said.unwrap_err().starts_with("GRANT:"), "{mode} ran it unasked");
    }
    let mut ruled = authority("auto");
    ruled.mode.session_rules.push(("shell".into(), ALLOW.into(), String::new()));
    ruled.mode.standing_rules.push(("shell".into(), ALLOW.into()));
    assert!(decide(&ruled, "shell", ALLOW, "sensitive", &s.description).is_err(), "no rule answers it");
    // Full bypass asks nothing, so the call arrives with no card: the handler refuses.
    assert!(decide(&authority("bypass_all"), "shell", ALLOW, "sensitive", &s.description).is_ok());
    assert_eq!(pressed(None, true), Err("Turn this on in Settings: it is yours to turn on.".to_string()));
    assert_eq!(pressed(None, false), Err(REFUSED.to_string()));
    assert_eq!(pressed(Some(""), false), Err(REFUSED.to_string()));
    assert_eq!(pressed(Some("request-1"), false), Ok(()));
    // A card allowed in Ask and spent after the mode moved to full bypass is refused.
    assert_eq!(pressed(Some("request-1"), true), Err(REFUSED.to_string()));
    let code = include_str!("../control_mail_sense.rs").split("#[cfg(all(test").next().unwrap();
    assert!(code.contains("pressed(card.as_deref(), full_bypass())?;") && code.contains(".always_asks()"), "the handler checks the card before it does anything");
    assert!(stop_spec().description.len() > 20 && !always_asked("shell", STOP), "the way back asks nothing");
}

/// 2. Allowed: the intent, the service, the result, the clock, in that order. A service that refuses
/// leaves the mirror off and starts nothing.
#[test]
fn allowing_writes_the_intent_calls_the_service_writes_the_result_and_starts_the_clock() {
    let w = World::new(Switch::Off, false);
    let m = w.machine();
    assert_eq!(m.allow(), Ok(Switch::On));
    assert_eq!(w.log(), ["mirror:turning_on", "set_enabled:true", "mirror:on", "clock:start"]);
    assert!(w.running.load(Ordering::SeqCst) && w.enabled.load(Ordering::SeqCst));

    let w = World::new(Switch::Off, false);
    w.refuses.store(true, Ordering::SeqCst);
    let m = w.machine();
    assert!(m.allow().is_err());
    assert_eq!(w.file(), Switch::Off);
    assert!(!w.running.load(Ordering::SeqCst), "nothing was started");
    assert!(!w.log().contains(&"clock:start".to_string()));

    // The intent cannot be kept: nothing is called.
    let w = World::new(Switch::Off, false);
    w.fail.lock().unwrap().push(Switch::TurningOn);
    assert!(w.machine().allow().is_err());
    assert!(!w.log().iter().any(|l| l.starts_with("set_enabled")));
}

/// 3. Off: the clock is stopped before the service is called; it ends at off; nothing is called
/// after it.
#[test]
fn stopping_stops_the_clock_before_it_calls_the_service() {
    let w = World::new(Switch::Off, false);
    let m = w.machine();
    m.allow().unwrap();
    w.log.lock().unwrap().clear();
    assert_eq!(m.stop(), Ok(Switch::Off));
    assert_eq!(w.log(), ["mirror:turning_off", "clock:stop", "set_enabled:false", "mirror:off"]);
    assert!(!w.enabled.load(Ordering::SeqCst) && !w.running.load(Ordering::SeqCst));
    w.log.lock().unwrap().clear();
    m.settle_at_start();
    assert_eq!(m.stop(), Ok(Switch::Off));
    assert!(w.log().is_empty(), "after it, nothing is called");
    let code = include_str!("../control_mail_sense.rs").split("#[cfg(all(test").next().unwrap();
    let stop = code.split("pub fn stop(&self)").nth(1).unwrap();
    assert!(stop.find("self.hand.stop_and_wait()").unwrap() < stop.find("self.service.set_enabled(false)").unwrap());
}

/// 4. A lost reply, and a lost save: the next start finds the intent, makes one `adapter_describe`,
/// and settles on what the service says, in both directions.
#[test]
fn a_lost_reply_or_a_lost_save_is_settled_at_the_next_start_from_one_describe() {
    for (service_took_it, want) in [(true, Switch::On), (false, Switch::Off)] {
        // Turning on: the reply is lost and the service cannot be asked just now.
        let w = World::new(Switch::Off, false);
        w.describe_down.store(true, Ordering::SeqCst);
        if service_took_it {
            w.takes_then_loses.store(true, Ordering::SeqCst);
        } else {
            w.refuses.store(true, Ordering::SeqCst);
        }
        assert!(w.machine().allow().is_err());
        assert_eq!(w.file(), Switch::TurningOn, "the intent is kept");
        // The next start.
        w.describe_down.store(false, Ordering::SeqCst);
        let before = w.describes.load(Ordering::SeqCst);
        let m = w.machine();
        m.settle_at_start();
        assert_eq!(w.describes.load(Ordering::SeqCst) - before, 1, "one adapter_describe");
        assert_eq!(w.file(), want);
        assert_eq!(w.running.load(Ordering::SeqCst), want == Switch::On);
        // Turning off: the intent is kept, and the next start completes it (the service is told off again).
        let w = World::new(Switch::On, true);
        w.describe_down.store(true, Ordering::SeqCst);
        if service_took_it {
            w.takes_then_loses.store(true, Ordering::SeqCst);
        } else {
            w.refuses.store(true, Ordering::SeqCst);
        }
        assert!(w.machine().stop().is_err());
        assert_eq!(w.file(), Switch::TurningOff);
        assert!(!w.running.load(Ordering::SeqCst), "the clock stays stopped");
        w.describe_down.store(false, Ordering::SeqCst);
        w.machine().settle_at_start();
        assert_eq!(w.file(), Switch::Off, "off wins in both cases");
        assert!(!w.enabled.load(Ordering::SeqCst) && !w.running.load(Ordering::SeqCst));
    }
    // The save of the result fails: the file still holds the intent, and the next start settles it.
    let w = World::new(Switch::Off, false);
    w.fail.lock().unwrap().push(Switch::On);
    assert_eq!(w.machine().allow(), Ok(Switch::On));
    assert_eq!(w.file(), Switch::TurningOn);
    w.fail.lock().unwrap().clear();
    w.machine().settle_at_start();
    assert_eq!(w.file(), Switch::On);
    assert!(w.running.load(Ordering::SeqCst));
    let w = World::new(Switch::On, true);
    w.fail.lock().unwrap().push(Switch::Off);
    // `off` and the cleanup's intent are one write: if it is lost the stop says so and the mirror holds the
    // intent (`turning_off`), and the next start completes it.
    assert!(w.machine().stop().is_err());
    assert_eq!(w.file(), Switch::TurningOff);
    w.fail.lock().unwrap().clear();
    w.machine().settle_at_start();
    assert_eq!(w.file(), Switch::Off);
}

/// 5. Two changes at once end in one of the two states, never between, and the service agrees.
#[test]
fn two_changes_at_once_end_in_one_state() {
    for _ in 0..50 {
        let w = World::new(Switch::Off, false);
        let m = Arc::new(w.machine());
        let (a, b) = (m.clone(), m.clone());
        let on = std::thread::spawn(move || a.allow());
        let off = std::thread::spawn(move || b.stop());
        let _ = (on.join().unwrap(), off.join().unwrap());
        let end = w.file();
        assert!(matches!(end, Switch::On | Switch::Off), "ended between: {end:?}");
        assert_eq!(w.enabled.load(Ordering::SeqCst), end == Switch::On, "the service agrees with the mirror");
        assert_eq!(w.running.load(Ordering::SeqCst), end == Switch::On, "and so does the clock");
    }
}

/// 12. The index switched off behind the shell's back: the clock stops, the mirror is off, `describe`
/// says off.
#[test]
fn an_index_switched_off_behind_our_back_leaves_the_mirror_off() {
    let w = World::new(Switch::Off, false);
    let m = w.machine();
    m.allow().unwrap();
    m.behind_our_back(1);
    assert_eq!(w.file(), Switch::Off);
    assert!(!w.running.load(Ordering::SeqCst));
    assert_eq!(status_for(w.file(), false, &Default::default()), json!({ "switch": "off", "running": false }));
    // A second report from the same run changes nothing.
    w.log.lock().unwrap().clear();
    m.behind_our_back(1);
    assert!(w.log().is_empty());
}

/// 13. What `describe` says holds no text of an account: the stats' own fields, and no others.
#[test]
fn describe_holds_counts_a_time_a_bool_and_allow_listed_words() {
    let stats = mail_sense::Stats {
        accounts: 2,
        last_sync: Some(1_800_000_000),
        trouble: true,
        vouching: vec!["hostinger", "other"],
        last_pump: Some(mail_sense::LastPump { at: 5, taken: 3, acked: 3, unreadable: 0, stop: "empty" }),
        unseen: Some(4),
    };
    let said = status_for(Switch::On, true, &stats);
    let mut keys: Vec<&str> = said.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["accounts", "last_pump", "last_sync", "running", "switch", "trouble", "unseen", "vouching"]);
    assert_eq!(said["unseen"], json!(4));
    // Not read: absent, never a guess; and with the switch off the count is not shown at all.
    assert!(status_for(Switch::On, true, &Default::default()).get("unseen").is_none());
    assert!(status_for(Switch::Off, false, &stats).get("unseen").is_none());
    assert_eq!(said["vouching"], json!(["hostinger", "other"]));
    let mut pump: Vec<&str> = said["last_pump"].as_object().unwrap().keys().map(String::as_str).collect();
    pump.sort_unstable();
    assert_eq!(pump, ["acked", "at", "stop", "taken", "unreadable"]);
    let none = status_for(Switch::TurningOn, false, &Default::default());
    assert_eq!((none["last_sync"].is_null(), none["last_pump"].is_null()), (true, true));
    let section = include_str!("../control_settings.rs").split("#[cfg(test)]").next().unwrap();
    assert!(section.contains("crate::control_mail_sense::status()"), "describe shell publishes it under settings");
}

/// The mirror is kept as `mind_mode` is: a word in the settings, read through the live handle.
#[test]
fn the_mirror_is_a_settings_word_and_only_this_file_writes_it() {
    for (file, src) in [("bridge.rs", include_str!("../bridge.rs")), ("control.rs", include_str!("../control.rs")), ("mail_tick.rs", include_str!("../mail_tick.rs"))] {
        assert!(!src.contains("set_mail_sense("), "{file} must not write the mirror");
    }
    for s in [Switch::Off, Switch::TurningOn, Switch::On, Switch::TurningOff] {
        assert_eq!(Switch::parse(s.word()), s);
    }
}

/// 2 (round 2). A stop the service did not confirm leaves the mirror at `turning_off` and the clock stopped,
/// and says what is true; the next start completes it; a failed intent write still stops it.
#[test]
fn a_stop_that_is_not_confirmed_never_restarts_the_clock_and_says_so() {
    let w = World::new(Switch::On, true);
    let m = w.machine();
    m.settle_at_start();
    assert!(w.running.load(Ordering::SeqCst));
    w.refuses.store(true, Ordering::SeqCst); // set_enabled(false) fails and the service is still on
    let said = m.stop().unwrap_err();
    assert!(said.contains("Nothing more is read") && said.contains("still there"), "{said}");
    assert_eq!(w.file(), Switch::TurningOff);
    assert!(!w.running.load(Ordering::SeqCst), "off wins: the clock was not started again");
    assert_eq!(w.log().iter().filter(|l| *l == "clock:start").count(), 1, "started once, at the start");
    // The next start completes it.
    w.machine().settle_at_start();
    assert_eq!((w.file(), w.enabled.load(Ordering::SeqCst), w.running.load(Ordering::SeqCst)), (Switch::Off, false, false));
    // A failed intent write: the stop still happens, and the result is written.
    let w = World::new(Switch::On, true);
    w.fail.lock().unwrap().push(Switch::TurningOff);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(m.stop(), Ok(Switch::Off));
    assert_eq!((w.file(), w.enabled.load(Ordering::SeqCst), w.running.load(Ordering::SeqCst)), (Switch::Off, false, false));
    // Both the intent and the service fail: the mirror still says on, the clock is stopped, the person is told.
    let w = World::new(Switch::On, true);
    w.fail.lock().unwrap().push(Switch::TurningOff);
    w.refuses.store(true, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert!(m.stop().is_err());
    assert_eq!((w.file(), w.running.load(Ordering::SeqCst)), (Switch::On, false));
}

/// 1 (round 2). With the mirror off nothing starts the service; the machine only reaches it through the
/// door's calls, which start it (`mail_sense::set_enabled`, `is_enabled`, `sync_once`), and never from the
/// Think arm.
#[test]
fn only_the_door_starts_the_service_and_the_think_arm_never_does() {
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let think = tick.split("pub fn on_think").nth(1).unwrap().split("/// The bridge's one call").next().unwrap();
    assert!(!think.contains("ensure") && !think.contains("sync_once") && !think.contains("set_enabled"));
    let door = include_str!("../../../yantrik-companion/src/mail_sense.rs").split("#[cfg(test)]").next().unwrap();
    let pump = door.split("pub fn pump_once").nth(1).unwrap().split("pub fn is_enabled").next().unwrap();
    assert!(!pump.contains("ensure()"), "the pump never starts the service");
    for f in ["pub fn is_enabled", "pub fn set_enabled"] {
        assert!(door.split(f).nth(1).unwrap().trim_start().lines().nth(1).unwrap().contains("ensure()"), "{f} starts the service first");
    }
}

/// 3 (round 3). The mode is asked inside the change lock: an `allow` that waited behind a change while the mode
/// moved to full bypass is refused, writes nothing and calls nothing.
#[test]
fn an_allow_that_waited_for_the_lock_is_refused_if_the_mode_moved_meanwhile() {
    let w = World::new(Switch::Off, false);
    let m = Arc::new(w.machine());
    let held = m.one_change(); // a stop in progress holds the change
    let waiting = {
        let m = m.clone();
        std::thread::spawn(move || m.allow())
    };
    std::thread::sleep(std::time::Duration::from_millis(100));
    w.bypass.store(true, Ordering::SeqCst); // the mode moves to full bypass while it waits
    drop(held);
    assert_eq!(waiting.join().unwrap(), Err(REFUSED.to_string()));
    assert!(w.log().is_empty(), "nothing written, nothing called: {:?}", w.log());
    assert_eq!(w.file(), Switch::Off);
    // And the check is the first thing the machine does inside the lock.
    let code = include_str!("../control_mail_sense.rs").split("#[cfg(all(test").next().unwrap();
    let allow = code.split("pub fn allow(&self)").nth(1).unwrap();
    assert!(allow.find("self.gate.full_bypass()").unwrap() < allow.find("self.store.write(Switch::TurningOn)").unwrap());
}

// ---- Off removes what the person never saw (#1863) ----------------------------------------------

fn removed_of(done: Result<Stopped, String>) -> Option<usize> {
    done.unwrap().removed
}

/// The confirmed stop: intent on disk, mirror off, `forget()` (the run ends and the commit lock is passed
/// through), and only then the removal; the count is the transaction's, the intent is cleared by it.
#[test]
fn a_confirmed_stop_removes_after_forget_and_reports_the_count() {
    let w = World::new(Switch::Off, false);
    w.wk_removes.store(3, Ordering::SeqCst);
    let m = w.machine();
    m.allow().unwrap();
    w.order.lock().unwrap().clear();
    assert_eq!(removed_of(m.stop_counted()), Some(3));
    assert_eq!(w.order(), ["forget", "clean"], "forget() first, the removal after, and not in forget()");
    assert_eq!((w.file(), w.cleanup()), (Switch::Off, Cleanup::Done));
    // The sentence of the action says what Off does, in the words the Settings row will use.
    assert!(stop_spec().description.contains("Stops mail checks, clears the mail index and removes the notes from mail you have not seen or acted on."));
}

/// The intent is on disk before the mirror says off: if it cannot be saved the mirror stays at `turning_off`,
/// nothing is removed, and the next start completes it.
#[test]
fn an_intent_that_cannot_be_kept_leaves_the_stop_unfinished_for_the_next_start() {
    let w = World::new(Switch::On, true);
    w.cleanup_fails.store(true, Ordering::SeqCst);
    let m = w.machine();
    assert!(m.stop().is_err());
    assert_eq!((w.file(), w.wk_calls.load(Ordering::SeqCst)), (Switch::TurningOff, 0));
    w.cleanup_fails.store(false, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!((w.file(), w.cleanup(), w.wk_calls.load(Ordering::SeqCst)), (Switch::Off, Cleanup::Done, 1));
}

/// 5. A crash between the service's Off and the removal: the intent is on disk and the rows are there. The next
/// start removes them without calling the service, and clears the intent.
#[test]
fn a_crash_after_the_services_off_is_finished_at_the_next_start_without_the_service() {
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Pending;
    let m = w.machine();
    m.settle_at_start();
    assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.cleanup(), w.file()), (1, Cleanup::Done, Switch::Off));
    assert!(w.log().is_empty(), "the service and the clock are not touched: {:?}", w.log());
    assert_eq!(w.describes.load(Ordering::SeqCst), 0);
    // Idempotent: the start after it does nothing.
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 1);
}

/// 6. The removal fails (or the worker is not there): the sense reads off with `cleanup: pending`, On is refused
/// with a plain sentence, the next start retries and succeeds.
#[test]
fn a_failed_removal_stays_pending_refuses_on_and_is_retried_at_the_next_start() {
    let w = World::new(Switch::Off, false);
    let m = w.machine();
    m.allow().unwrap();
    w.wk_fails.store(true, Ordering::SeqCst);
    assert_eq!(removed_of(m.stop_counted()), None, "could not finish");
    assert_eq!((w.file(), w.cleanup()), (Switch::Off, Cleanup::Pending));
    assert!(!w.running.load(Ordering::SeqCst), "the sense is stopped");
    let said = with_cleanup(status_for(Switch::Off, false, &Default::default()), w.cleanup());
    assert_eq!(said, json!({ "switch": "off", "running": false, "cleanup": "pending" }));
    w.log.lock().unwrap().clear();
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert!(w.log().is_empty(), "On wrote nothing and called nothing: {:?}", w.log());
    assert_eq!(w.file(), Switch::Off);
    // The next start retries, and succeeds.
    w.wk_fails.store(false, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert!(w.log().is_empty(), "the retry is local: {:?}", w.log());
    assert!(m.allow().is_ok());
    // And a stop again with the intent left over finishes it, if the person asks for it.
    *w.cleanup.lock().unwrap() = Cleanup::Pending;
    let m = w.machine();
    m.stop().unwrap();
}

/// The Think arm finishes a pending removal by itself while the switch is off, and never while a change is
/// in progress or the switch is not off.
#[test]
fn the_think_arm_finishes_a_pending_removal_only_while_off_and_idle() {
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Pending;
    let m = w.machine();
    {
        let _busy = m.one_change();
        assert_eq!(m.serve_pending(|| panic!("a change owns the lock")), None, "waits only briefly, then leaves it pending");
    }
    assert_eq!(m.serve_pending(|| Err(())), None);
    assert_eq!(w.cleanup(), Cleanup::Pending, "a failed removal keeps the intent");
    assert_eq!(m.serve_pending(|| Ok(2)), Some(2));
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!(m.serve_pending(|| panic!("nothing pending")), None);
    *w.file.lock().unwrap() = Switch::On;
    *w.cleanup.lock().unwrap() = Cleanup::Pending;
    assert_eq!(m.serve_pending(|| panic!("the switch is not off")), None);
}

/// 7. Off, then On at once: the stop waits for the worker with NO lock held, so On is answered at once, and
/// refused (the removal is owed) until it has committed; then it goes through. A mail taken after the new On is
/// never reached by the old run's removal.
#[test]
fn on_is_refused_while_the_removal_of_the_run_before_it_is_owed() {
    let w = World::new(Switch::Off, false);
    let m = Arc::new(w.machine());
    m.allow().unwrap();
    w.wk_held.store(true, Ordering::SeqCst); // the worker has not come to its turn
    let stop = {
        let m = m.clone();
        std::thread::spawn(move || m.stop_counted())
    };
    while w.cleanup() != Cleanup::Pending {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The lock is free: On is answered at once, with the plain sentence, and writes and starts nothing.
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert!(!w.running.load(Ordering::SeqCst));
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
    w.wk_held.store(false, Ordering::SeqCst);
    assert_eq!(stop.join().unwrap().unwrap().removed, Some(0));
    assert_eq!(m.allow(), Ok(Switch::On));
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 1);
    assert_eq!(w.order().iter().filter(|e| *e == "clean").count(), 1);
    assert!(w.running.load(Ordering::SeqCst));
    // A delayed request arriving after the new On deletes nothing: the worker's check refuses it.
    assert_eq!(m.serve_cleanup(&|| panic!("On: nothing is pending, and nothing is removed")), Err(()));
}

/// 8. A machine that was already off, with rows from before: the first start sweeps them once, and the service
/// is not called at all (no describe, no switch, no clock).
#[test]
fn an_already_off_machine_is_swept_once_without_waking_the_service() {
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Unswept;
    assert!(w.machine().cleanup_due());
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 1);
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!((w.describes.load(Ordering::SeqCst), w.log().len()), (0, 0), "the service was called {} times: {:?}", w.describes.load(Ordering::SeqCst), w.log());
    assert!(!w.machine().cleanup_due());
    w.machine().settle_at_start();
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 1, "once");
}

/// 9. An Off found behind the shell's back, and a stale epoch: the first removes after confirmation, the second
/// (a run that already ended) removes nothing. A restart, a lock and Private mode never reach the machine.
#[test]
fn only_a_confirmed_off_removes_and_a_stale_run_removes_nothing() {
    let w = World::new(Switch::On, true);
    let m = w.machine();
    m.settle_at_start();
    w.running.store(false, Ordering::SeqCst);
    m.behind_our_back(1); // the run is no longer the clock's: nothing happens
    assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.file()), (0, Switch::On));
    w.running.store(true, Ordering::SeqCst);
    w.enabled.store(false, Ordering::SeqCst);
    m.behind_our_back(1);
    assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.file(), w.cleanup()), (1, Switch::Off, Cleanup::Done));
    // Nothing else in the shell asks for a removal: not the clock's pauses, not `forget()`.
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let ours = tick.matches("remove_unseen").count() + tick.matches("request_cleanup").count();
    assert_eq!(ours, 1, "mail_tick has one removal call, in the Think arm's cleanup turn");
    let door = include_str!("../../../yantrik-companion/src/mail_sense.rs").split("#[cfg(test)]").next().unwrap();
    let forget = door.split("pub fn forget()").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(!forget.contains("remove_unseen") && !forget.contains("DELETE") && !forget.contains("conn"), "forget() deletes nothing");
    let sync = door.split("fn sync_on").nth(1).unwrap().split("pub fn pump_once").next().unwrap();
    assert!(!sync.contains("remove_unseen") && !sync.contains("request_cleanup"), "Restarted and Off from a sync delete nothing");
}

/// 11. The clock failing to start ends the run through `stop_if` and `forget()` alone: no removal is asked for.
#[test]
fn a_run_that_ends_without_a_confirmed_off_removes_nothing() {
    let w = World::new(Switch::On, true);
    let m = w.machine();
    m.settle_at_start();
    assert!(w.running.load(Ordering::SeqCst));
    // The shell's `Ports::end_run` is `mail_sense::forget()` and nothing more.
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let end_run = tick.split("fn end_run(&self) {").nth(1).unwrap().split("fn went_off").next().unwrap();
    assert!(end_run.contains("mail_sense::forget()") && !end_run.contains("remove") && !end_run.contains("cleanup"));
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
}

/// Boot looks at the cleanup while the mirror is off, and only then; the Think arm's cleanup turn is the one
/// place the worker is asked.
#[test]
fn the_boot_call_and_the_think_arm_are_wired_for_the_cleanup() {
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let boot = tick.split("pub fn start_at_boot()").nth(1).unwrap().split('}').next().unwrap();
    assert!(boot.contains("mirror() == Switch::Off") && boot.contains("cleanup_due()"));
    let bridge = include_str!("../bridge.rs");
    assert_eq!(bridge.matches("crate::mail_tick::on_worker_turn(").count(), 2, "the Think arm and the command");
    assert!(bridge.contains("CompanionCommand::MailSenseAsk"), "the worker has a command of its own for it");
    assert!(Cleanup::parse(None).word().is_empty() && Cleanup::parse(Some("pending")) == Cleanup::Pending && Cleanup::parse(Some("done")) == Cleanup::Done);
}

// ---- round 2: the states around the removal ------------------------------------------------------

/// 1. A failed upgrade sweep: `pending` is on disk before the worker is asked, so On is refused, a second Off
/// retries, and the local retry succeeds, with the service called zero times throughout.
#[test]
fn a_failed_upgrade_sweep_is_owed_refuses_on_and_is_retried_without_the_service() {
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Unswept;
    // Before the boot sweep has begun: On is already refused (never swept, and off).
    assert_eq!(w.machine().allow(), Err(CLEANING.to_string()));
    w.wk_fails.store(true, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.cleanup(), Cleanup::Pending, "owed before and after the failed dispatch");
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert_eq!(removed_of(m.stop_counted()), None, "Off pressed again: retried, still fails");
    assert_eq!(w.cleanup(), Cleanup::Pending);
    w.wk_fails.store(false, Ordering::SeqCst);
    assert_eq!(removed_of(m.stop_counted()), Some(0));
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!((w.describes.load(Ordering::SeqCst), w.log().len()), (0, 0), "the service was never called: {:?}", w.log());
    assert!(!w.running.load(Ordering::SeqCst));
    // A sweep whose intent cannot be saved asks nothing and deletes nothing.
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Unswept;
    w.cleanup_fails.store(true, Ordering::SeqCst);
    w.machine().settle_at_start();
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
    assert_eq!(removed_of(w.machine().stop_counted()), None);
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
}

/// On racing the boot sweep: while the worker has not answered, On is refused.
#[test]
fn on_racing_the_boot_sweep_is_refused() {
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Unswept;
    w.wk_held.store(true, Ordering::SeqCst);
    let m = Arc::new(w.machine());
    let boot = {
        let m = m.clone();
        std::thread::spawn(move || m.settle_at_start())
    };
    while w.cleanup() != Cleanup::Pending {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert_eq!(w.describes.load(Ordering::SeqCst), 0);
    w.wk_held.store(false, Ordering::SeqCst);
    boot.join().unwrap();
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!(m.allow(), Ok(Switch::On));
}

/// 2. `off` and `pending` are one write: if it fails neither changes; and a `pending` marker beside `on` or
/// `turning_off` (a crash, an older file) wins at start: no clock, no read, no call to the service, only the
/// local retry, which ends at `off` + `done`.
#[test]
fn off_and_pending_are_one_write_and_a_pending_marker_wins_at_start() {
    let w = World::new(Switch::On, true);
    w.machine().settle_at_start();
    w.fail.lock().unwrap().push(Switch::Off);
    assert!(w.machine().stop().is_err());
    assert_eq!((w.file(), w.cleanup(), w.wk_calls.load(Ordering::SeqCst)), (Switch::TurningOff, Cleanup::Done, 0), "neither changed");
    for from in [Switch::On, Switch::TurningOff, Switch::TurningOn] {
        let w = World::new(from, false);
        *w.cleanup.lock().unwrap() = Cleanup::Pending;
        w.describe_down.store(true, Ordering::SeqCst);
        w.refuses.store(true, Ordering::SeqCst);
        let m = w.machine();
        m.settle_at_start();
        let log = w.log();
        assert!(!log.iter().any(|e| e == "clock:start" || e == "describe" || e.starts_with("set_enabled")), "{from:?}: {log:?}");
        assert!(!w.running.load(Ordering::SeqCst), "{from:?}: no clock");
        assert_eq!((w.file(), w.cleanup(), w.wk_calls.load(Ordering::SeqCst)), (Switch::Off, Cleanup::Done, 1), "{from:?}");
        assert_eq!(w.describes.load(Ordering::SeqCst), 0);
    }
    // And the admission gate the clock and the pump read: a pending marker reads as off whatever the switch says.
    let src = include_str!("../control_mail_sense.rs").split("#[cfg(all(test").next().unwrap();
    let gate = src.split("pub fn mirror() -> Switch").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(gate.contains("Cleanup::Pending") && gate.contains("settings_readable()"));
}

/// 3. Settings that cannot be read, or hold words this code does not know: nothing is read, nothing is deleted,
/// On and Off say so, the worker's check refuses; beside it the valid upgrade (no marker) is swept.
#[test]
fn settings_that_cannot_be_read_delete_nothing_and_say_so() {
    for (switch, service_on) in [(Switch::Off, false), (Switch::On, true)] {
        let w = World::new(switch, service_on);
        *w.cleanup.lock().unwrap() = Cleanup::Unswept;
        w.unreadable.store(true, Ordering::SeqCst);
        let m = w.machine();
        m.settle_at_start();
        assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.describes.load(Ordering::SeqCst)), (0, 0));
        assert!(w.log().is_empty() && !w.running.load(Ordering::SeqCst), "{:?}", w.log());
        assert_eq!(m.allow(), Err(UNREADABLE.to_string()));
        assert_eq!(m.stop(), Err(UNREADABLE.to_string()));
        assert_eq!(m.serve_cleanup(&|| panic!("nothing is deleted from a setting that cannot be read")), Err(()));
        assert!(!m.cleanup_due() && w.log().is_empty());
        assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
    }
    assert_eq!(with_unreadable(json!({ "switch": "off", "running": false })), json!({ "switch": "off", "running": false, "setting": "unreadable" }));
    // The words: an unknown switch word or marker word is unreadable; a file from before the marker is the upgrade.
    assert_eq!(Switch::try_parse("garbage"), None);
    assert_eq!((Switch::try_parse(""), Switch::try_parse("on")), (Some(Switch::Off), Some(Switch::On)));
    assert_eq!(Cleanup::try_parse(Some("garbage")), None);
    assert_eq!(Cleanup::try_parse(Some("")), None);
    assert_eq!((Cleanup::try_parse(None), Cleanup::try_parse(Some("done"))), (Some(Cleanup::Unswept), Some(Cleanup::Done)));
    // The valid upgrade beside it: off, no marker: swept once.
    let w = World::new(Switch::Off, false);
    *w.cleanup.lock().unwrap() = Cleanup::Unswept;
    w.machine().settle_at_start();
    assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.cleanup()), (1, Cleanup::Done));
    // The shell's own reading: a damaged file reads as defaults, and the defaults are `done`, not "never swept".
    let st = include_str!("../wire/settings.rs").split("#[cfg(test)]").next().unwrap();
    assert!(st.contains("mail_sense_cleanup: Some(\"done\".into())") && st.contains("UNREADABLE.store(true"));
}

/// 4. The removal is a command on the worker's own queue, not a Think tick; an Off found behind the shell's
/// back at the same moment does not wait for the worker; a stale or repeated request deletes nothing.
#[test]
fn the_wait_for_the_worker_holds_no_lock_and_an_off_behind_our_back_is_not_held_up() {
    let w = World::new(Switch::On, true);
    let m = Arc::new(w.machine());
    m.settle_at_start();
    w.wk_held.store(true, Ordering::SeqCst);
    let stop = {
        let m = m.clone();
        std::thread::spawn(move || m.stop_counted())
    };
    while w.cleanup() != Cleanup::Pending {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let behind = {
        let m = m.clone();
        std::thread::spawn(move || m.behind_our_back(1))
    };
    let t = std::time::Instant::now();
    behind.join().unwrap();
    assert!(t.elapsed() < std::time::Duration::from_secs(2), "not held behind the stop's wait for the worker");
    w.wk_held.store(false, Ordering::SeqCst);
    assert_eq!(stop.join().unwrap().unwrap().removed, Some(0));
    // A repeated request after it has committed deletes nothing.
    assert_eq!(m.serve_cleanup(&|| panic!("repeated: nothing is pending")), Err(()));
    let bridge = include_str!("../bridge.rs");
    let arm = bridge.split("Ok(CompanionCommand::MailSenseAsk) => {").nth(1).unwrap().split("Ok(CompanionCommand::").next().unwrap();
    assert!(arm.contains("on_worker_turn"), "an idle worker answers the command at once");
    let private = bridge.split("fn paused_while_private").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(!private.contains("MailSenseAsk"), "the removal runs in Private mode: it only removes");
    let stop_fn = include_str!("../control_mail_sense.rs").split("pub fn stop_counted").nth(1).unwrap().split("fn stop_locked").next().unwrap();
    assert!(stop_fn.contains("self.dispatch()") && stop_fn.find("one_change()").unwrap() < stop_fn.find("self.dispatch()").unwrap());
    assert!(stop_fn.contains("};"), "the lock's scope ends before the wait");
}
