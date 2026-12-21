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
        }
    }
    fn machine(&self) -> Machine {
        self.running.store(false, Ordering::SeqCst);
        Machine::new(
            Box::new(File { file: self.file.clone(), log: self.log.clone(), fail: self.fail.clone() }),
            Box::new(Svc {
                enabled: self.enabled.clone(),
                log: self.log.clone(),
                describes: self.describes.clone(),
                takes_then_loses: self.takes_then_loses.clone(),
                refuses: self.refuses.clone(),
                describe_down: self.describe_down.clone(),
            }),
            Box::new(Clk { running: self.running.clone(), log: self.log.clone() }),
            Box::new(FakeMode(self.bypass.clone())),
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
    assert_eq!(w.machine().stop(), Ok(Switch::Off));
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
    };
    let said = status_for(Switch::On, true, &stats);
    let mut keys: Vec<&str> = said.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["accounts", "last_pump", "last_sync", "running", "switch", "trouble", "vouching"]);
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
