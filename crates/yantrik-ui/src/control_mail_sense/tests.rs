//! The switch over a fake store, service and clock: no network, no real service.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use yantrik_ipc_transport::always_asked::always_asked;
use yantrik_ipc_transport::gate::{always_asks, decide, Authority, Mode};

use super::*;

/// What was done, in order.
type Log = Arc<Mutex<Vec<String>>>;

/// The state file: what the next start reads. A failed save changes neither what is stored nor what `load`
/// sees (like the real file: renamed whole or not at all).
struct File {
    file: Arc<Mutex<Switch>>,
    cleanup: Arc<Mutex<Cleanup>>,
    generation: Arc<AtomicU64>,
    log: Log,
    /// A save of a state with one of these switches fails.
    fail: Arc<Mutex<Vec<Switch>>>,
    /// A save that changes the cleanup fails.
    cleanup_fails: Arc<AtomicBool>,
    /// The state cannot be read (a file that cannot be opened, not this format, an unknown word).
    unreadable: Arc<AtomicBool>,
    /// Every save, in order, for the tests that count them.
    saves: Arc<AtomicUsize>,
}

impl Store for File {
    fn load(&self) -> Loaded {
        if self.unreadable.load(Ordering::SeqCst) {
            return Loaded::Unreadable;
        }
        Loaded::Valid(State { switch: *self.file.lock().unwrap(), cleanup: *self.cleanup.lock().unwrap(), generation: self.generation.load(Ordering::SeqCst) })
    }
    fn save(&self, s: &State) -> Result<(), String> {
        self.saves.fetch_add(1, Ordering::SeqCst);
        let mut file = self.file.lock().unwrap();
        let mut cleanup = self.cleanup.lock().unwrap();
        if *file != s.switch {
            self.log.lock().unwrap().push(format!("mirror:{}", s.switch.word()));
        }
        if self.fail.lock().unwrap().contains(&s.switch) || (*cleanup != s.cleanup && self.cleanup_fails.load(Ordering::SeqCst)) {
            return Err("not saved".into());
        }
        *file = s.switch;
        *cleanup = s.cleanup;
        self.generation.store(s.generation, Ordering::SeqCst);
        Ok(())
    }
}

/// The companion worker: what it was asked, in order with the service's `forget()`, and how it answers. Its
/// commit is the machine's own `serve_cleanup`, as the real worker's is.
struct Wk {
    order: Log,
    calls: Arc<AtomicUsize>,
    fails: Arc<AtomicBool>,
    /// The worker is away: nothing answers.
    away: Arc<AtomicBool>,
    /// What it removes, when it works.
    removes: usize,
    /// While set, the worker has not come to its turn (the call waits).
    held: Arc<AtomicBool>,
    /// While set, the worker has committed but its reply has not arrived.
    reply_held: Arc<AtomicBool>,
    /// The generations it was asked for.
    asked: Arc<Mutex<Vec<u64>>>,
}

impl Cleaner for Wk {
    fn run(&self, generation: u64, machine: &Machine) -> Result<usize, ()> {
        self.asked.lock().unwrap().push(generation);
        while self.held.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if self.away.load(Ordering::SeqCst) {
            return Err(());
        }
        let r = machine.serve_cleanup(generation, &|| {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.order.lock().unwrap().push("clean".into());
            if self.fails.load(Ordering::SeqCst) {
                return Err(());
            }
            Ok(self.removes)
        });
        while self.reply_held.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        r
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
    wk_away: Arc<AtomicBool>,
    wk_reply_held: Arc<AtomicBool>,
    wk_asked: Arc<Mutex<Vec<u64>>>,
    generation: Arc<AtomicU64>,
    saves: Arc<AtomicUsize>,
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
            wk_away: Arc::new(AtomicBool::new(false)),
            wk_reply_held: Arc::new(AtomicBool::new(false)),
            wk_asked: Arc::new(Mutex::new(Vec::new())),
            generation: Arc::new(AtomicU64::new(0)),
            saves: Arc::new(AtomicUsize::new(0)),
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
                cleanup: self.cleanup.clone(),
                generation: self.generation.clone(),
                log: self.log.clone(),
                fail: self.fail.clone(),
                cleanup_fails: self.cleanup_fails.clone(),
                unreadable: self.unreadable.clone(),
                saves: self.saves.clone(),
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
                away: self.wk_away.clone(),
                removes: self.wk_removes.load(Ordering::SeqCst),
                held: self.wk_held.clone(),
                reply_held: self.wk_reply_held.clone(),
                asked: self.wk_asked.clone(),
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
    assert!(allow.find("self.gate.full_bypass()").unwrap() < allow.find("switch: Switch::TurningOn").unwrap());
}

// ---- Off removes what the person never saw (#1863) ----------------------------------------------

fn removed_of(done: Result<Stopped, String>) -> Option<usize> {
    done.unwrap().removed
}

impl World {
    /// The state as a start would find it.
    fn set(&self, switch: Switch, cleanup: Cleanup, generation: u64) {
        *self.file.lock().unwrap() = switch;
        *self.cleanup.lock().unwrap() = cleanup;
        self.generation.store(generation, Ordering::SeqCst);
    }
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    fn asked(&self) -> Vec<u64> {
        self.wk_asked.lock().unwrap().clone()
    }
}

/// The confirmed stop: `off` + `pending` + the next generation in one write, `forget()` (the run ends and the
/// commit lock is passed through), and only then the removal for that generation; the count is the
/// transaction's, and the worker's commit writes `done`.
#[test]
fn a_confirmed_stop_removes_after_forget_and_reports_the_count() {
    let w = World::new(Switch::Off, false);
    w.wk_removes.store(3, Ordering::SeqCst);
    let m = w.machine();
    m.allow().unwrap();
    w.order.lock().unwrap().clear();
    assert_eq!(removed_of(m.stop_counted()), Some(3));
    assert_eq!(w.order(), ["forget", "clean"], "forget() first, the removal after, and not in forget()");
    assert_eq!((w.file(), w.cleanup(), w.generation()), (Switch::Off, Cleanup::Done, 1));
    assert_eq!(w.asked(), [1], "the request carries the generation of its Off");
    // The sentence of the action says what Off does, in the words the Settings row will use.
    assert!(stop_spec().description.contains("Stops mail checks, clears the mail index and removes the notes from mail you have not seen or acted on."));
}

/// A write that fails changes nothing and asks nothing: the state is as it was, the worker gets no request, and
/// admission stays as it was. The next start completes it.
#[test]
fn a_failed_write_of_off_and_pending_asks_nothing_and_changes_nothing() {
    let w = World::new(Switch::On, true);
    w.machine().settle_at_start();
    w.cleanup_fails.store(true, Ordering::SeqCst);
    let m = w.machine();
    assert!(m.stop().is_err());
    assert_eq!((w.file(), w.cleanup(), w.generation()), (Switch::TurningOff, Cleanup::Done, 0), "the state is as it was");
    assert!(w.asked().is_empty(), "the worker was asked nothing");
    assert_ne!(m.mirror(), Switch::On, "nothing is read");
    w.cleanup_fails.store(false, Ordering::SeqCst);
    w.machine().settle_at_start();
    assert_eq!((w.file(), w.cleanup(), w.generation(), w.asked()), (Switch::Off, Cleanup::Done, 1, vec![1]));
}

/// 5. A crash between the service's Off and the removal: `off` + `pending` is on disk. The next start removes,
/// without calling the service, and the worker's commit clears it.
#[test]
fn a_crash_after_the_services_off_is_finished_at_the_next_start_without_the_service() {
    let w = World::new(Switch::Off, false);
    w.set(Switch::Off, Cleanup::Pending, 4);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!((w.asked(), w.cleanup(), w.file()), (vec![4], Cleanup::Done, Switch::Off));
    assert!(w.log().is_empty(), "the service and the clock are not touched: {:?}", w.log());
    assert_eq!(w.describes.load(Ordering::SeqCst), 0);
    // Idempotent: the start after it does nothing.
    w.machine().settle_at_start();
    assert_eq!(w.asked(), [4]);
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
    // The next start retries, and succeeds.
    w.wk_fails.store(false, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert!(w.log().is_empty(), "the retry is local: {:?}", w.log());
    assert!(m.allow().is_ok());
    // And a stop again with the intent left over finishes it, if the person asks for it.
    w.set(Switch::Off, Cleanup::Pending, 9);
    assert_eq!(removed_of(w.machine().stop_counted()), Some(0));
    assert_eq!(w.cleanup(), Cleanup::Done);
}

/// The Think arm finishes a pending removal by itself while the switch is off, for the generation the file says,
/// and never while a change is in progress or the switch is not off.
#[test]
fn the_think_arm_finishes_a_pending_removal_only_while_off_and_idle() {
    let w = World::new(Switch::Off, false);
    w.set(Switch::Off, Cleanup::Pending, 2);
    let m = w.machine();
    {
        let _busy = m.one_change();
        assert_eq!(m.serve_pending(|| panic!("a change owns the lock")), None, "waits only briefly, then leaves it pending");
    }
    assert_eq!(m.serve_pending(|| Err(())), None);
    assert_eq!(w.cleanup(), Cleanup::Pending, "a failed removal keeps the intent");
    assert_eq!(m.serve_pending(|| Ok(2)), Some(2));
    assert_eq!((w.cleanup(), w.generation()), (Cleanup::Done, 2));
    assert_eq!(m.serve_pending(|| panic!("nothing pending")), None);
    w.set(Switch::On, Cleanup::Pending, 3);
    assert_eq!(m.serve_pending(|| panic!("the switch is not off")), None);
}

/// 7. Off, then On at once: the stop waits for the worker with NO lock held, so On is answered at once, and
/// refused (the removal is owed) until it has committed; then it goes through. A delayed request after the new
/// On deletes nothing.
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
    assert_eq!(m.allow(), Err(CLEANING.to_string()), "answered at once: the lock is free");
    assert!(!w.running.load(Ordering::SeqCst));
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 0);
    w.wk_held.store(false, Ordering::SeqCst);
    assert_eq!(stop.join().unwrap().unwrap().removed, Some(0));
    assert_eq!(m.allow(), Ok(Switch::On));
    assert_eq!(w.wk_calls.load(Ordering::SeqCst), 1);
    assert!(w.running.load(Ordering::SeqCst));
    // A delayed request arriving after the new On deletes nothing: the worker's check refuses it.
    assert_eq!(m.serve_cleanup(1, &|| panic!("On: nothing is pending, and nothing is removed")), Err(()));
}

/// 9. An Off found behind the shell's back removes after confirmation; a stale epoch removes nothing.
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
    assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.file(), w.cleanup(), w.generation()), (1, Switch::Off, Cleanup::Done, 1));
    // Nothing else in the shell asks for a removal: not the clock's pauses, not `forget()`.
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let ours = tick.matches("remove_unseen").count() + tick.matches("request_cleanup").count();
    assert_eq!(ours, 1, "mail_tick has one removal call, in the worker's turn");
    let door = include_str!("../../../yantrik-companion/src/mail_sense.rs").split("#[cfg(test)]").next().unwrap();
    let forget = door.split("pub fn forget()").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(!forget.contains("remove_unseen") && !forget.contains("DELETE") && !forget.contains("conn"), "forget() deletes nothing");
    let sync = door.split("fn sync_on").nth(1).unwrap().split("pub fn pump_once").next().unwrap();
    assert!(!sync.contains("remove_unseen") && !sync.contains("request_cleanup"), "Restarted and Off from a sync delete nothing");
}

/// 11. The clock failing to start ends the run through `forget()` alone: no removal is asked for.
#[test]
fn a_run_that_ends_without_a_confirmed_off_removes_nothing() {
    let w = World::new(Switch::On, true);
    w.machine().settle_at_start();
    assert!(w.running.load(Ordering::SeqCst));
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let end_run = tick.split("fn end_run(&self) {").nth(1).unwrap().split("fn went_off").next().unwrap();
    assert!(end_run.contains("mail_sense::forget()") && !end_run.contains("remove") && !end_run.contains("cleanup"));
    assert!(w.asked().is_empty());
}

/// Boot looks at a removal owed, and the worker has a command of its own for it.
#[test]
fn the_boot_call_and_the_think_arm_are_wired_for_the_cleanup() {
    let tick = include_str!("../mail_tick.rs").split("#[cfg(all(test").next().unwrap();
    let boot = tick.split("pub fn start_at_boot()").nth(1).unwrap().split('}').next().unwrap();
    assert!(boot.contains("mirror() == Switch::Off") && boot.contains("cleanup_due()"));
    let bridge = include_str!("../bridge.rs");
    assert_eq!(bridge.matches("crate::mail_tick::on_worker_turn(").count(), 2, "the Think arm and the command");
    assert!(bridge.contains("CompanionCommand::MailSenseAsk"), "the worker has a command of its own for it");
}

/// 1 (round 2). A removal owed at boot (a crash left it `pending`) refuses On, and a failed retry stays owed and is
/// retried without the service; before the boot retry has begun, On is already refused.
#[test]
fn a_failed_retry_at_boot_stays_owed_refuses_on_and_is_retried_without_the_service() {
    let w = World::new(Switch::Off, false);
    w.set(Switch::Off, Cleanup::Pending, 1);
    assert_eq!(w.machine().allow(), Err(CLEANING.to_string()), "before the boot sweep has begun");
    w.wk_fails.store(true, Ordering::SeqCst);
    let m = w.machine();
    m.settle_at_start();
    assert_eq!(w.cleanup(), Cleanup::Pending);
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert_eq!(removed_of(m.stop_counted()), None, "Off pressed again: retried, still fails");
    w.wk_fails.store(false, Ordering::SeqCst);
    assert_eq!(removed_of(m.stop_counted()), Some(0));
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!((w.describes.load(Ordering::SeqCst), w.log().len()), (0, 0), "the service was never called: {:?}", w.log());
    assert!(!w.running.load(Ordering::SeqCst));
}

/// On racing the boot retry: while the worker has not answered, On is refused.
#[test]
fn on_racing_the_boot_retry_is_refused() {
    let w = World::new(Switch::Off, false);
    w.set(Switch::Off, Cleanup::Pending, 1);
    w.wk_held.store(true, Ordering::SeqCst);
    let m = Arc::new(w.machine());
    let boot = {
        let m = m.clone();
        std::thread::spawn(move || m.settle_at_start())
    };
    while w.asked().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(m.allow(), Err(CLEANING.to_string()));
    assert_eq!(w.describes.load(Ordering::SeqCst), 0);
    w.wk_held.store(false, Ordering::SeqCst);
    boot.join().unwrap();
    assert_eq!(w.cleanup(), Cleanup::Done);
    assert_eq!(m.allow(), Ok(Switch::On));
}

/// 2 (round 2). A `pending` marker beside `on`, `turning_on` or `turning_off` wins at start: no clock, no read,
/// no call to the service, only the local retry, which ends at `off` + `done`.
#[test]
fn a_pending_marker_wins_at_start() {
    for from in [Switch::On, Switch::TurningOff, Switch::TurningOn] {
        let w = World::new(from, false);
        w.set(from, Cleanup::Pending, 5);
        w.describe_down.store(true, Ordering::SeqCst);
        w.refuses.store(true, Ordering::SeqCst);
        let m = w.machine();
        assert_eq!(m.mirror(), Switch::Off, "{from:?}: the admission gate reads off while pending");
        m.settle_at_start();
        let log = w.log();
        assert!(!log.iter().any(|e| e == "clock:start" || e == "describe" || e.starts_with("set_enabled")), "{from:?}: {log:?}");
        assert!(!w.running.load(Ordering::SeqCst), "{from:?}: no clock");
        assert_eq!((w.file(), w.cleanup(), w.asked(), w.describes.load(Ordering::SeqCst)), (Switch::Off, Cleanup::Done, vec![5], 0), "{from:?}");
    }
}

/// 3 (round 2). A state that cannot be read: nothing is read, nothing is deleted, On and Off say so, the
/// worker's check refuses.
#[test]
fn a_state_that_cannot_be_read_deletes_nothing_and_says_so() {
    for (switch, cleanup, service_on) in [(Switch::Off, Cleanup::Pending, false), (Switch::On, Cleanup::Done, true)] {
        let w = World::new(switch, service_on);
        w.set(switch, cleanup, 3);
        w.unreadable.store(true, Ordering::SeqCst);
        let m = w.machine();
        m.settle_at_start();
        assert_eq!((w.wk_calls.load(Ordering::SeqCst), w.describes.load(Ordering::SeqCst)), (0, 0));
        assert!(w.log().is_empty() && !w.running.load(Ordering::SeqCst) && w.asked().is_empty(), "{:?}", w.log());
        assert_eq!(m.allow(), Err(UNREADABLE.to_string()));
        assert_eq!(m.stop(), Err(UNREADABLE.to_string()));
        assert_eq!(m.serve_cleanup(3, &|| panic!("nothing is deleted from a state that cannot be read")), Err(()));
        assert_eq!(m.mirror(), Switch::Off);
        assert!(!m.cleanup_due() && w.log().is_empty());
    }
    assert_eq!(with_unreadable(json!({ "switch": "off", "running": false }), "unreadable"), json!({ "switch": "off", "running": false, "setting": "unreadable" }));
}

/// 4 (round 2). The removal is a command on the worker's own queue; an Off found behind the shell's back at the
/// same moment does not wait for the worker; the wait holds no lock.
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
    assert_eq!(m.serve_cleanup(1, &|| panic!("repeated: nothing is pending")), Err(()));
    let bridge = include_str!("../bridge.rs");
    let arm = bridge.split("Ok(CompanionCommand::MailSenseAsk) => {").nth(1).unwrap().split("Ok(CompanionCommand::").next().unwrap();
    assert!(arm.contains("on_worker_turn"), "an idle worker answers the command at once");
    let private = bridge.split("fn paused_while_private").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(!private.contains("MailSenseAsk"), "the removal runs in Private mode: it only removes");
    let stop_fn = include_str!("../control_mail_sense.rs").split("pub fn stop_counted").nth(1).unwrap().split("fn stop_locked").next().unwrap();
    assert!(stop_fn.find("self.stop_locked()").unwrap() < stop_fn.find("};").unwrap() && stop_fn.find("};").unwrap() < stop_fn.find("self.dispatch(").unwrap(), "the lock's scope ends before the wait");
}

// ---- round 3: the state has its own file --------------------------------------------------------

/// 3. Off A's success is held back; On; Off B with the worker away (B is `pending`); A's success arrives: the
/// state still says `pending` for B, On is still refused, and B's own cleanup then ends it.
#[test]
fn a_late_success_for_an_older_off_writes_nothing() {
    let w = World::new(Switch::Off, false);
    let m = Arc::new(w.machine());
    m.allow().unwrap();
    w.wk_reply_held.store(true, Ordering::SeqCst); // A commits; its reply is held back
    let a = {
        let m = m.clone();
        std::thread::spawn(move || m.stop_counted())
    };
    while !(w.generation() == 1 && w.cleanup() == Cleanup::Done) {
        std::thread::sleep(std::time::Duration::from_millis(5)); // A's own worker committed `done`
    }
    assert_eq!(w.generation(), 1);
    m.allow().unwrap(); // On, as A is done
    w.wk_away.store(true, Ordering::SeqCst);
    assert_eq!(removed_of(m.stop_counted()), None, "B: the worker is away");
    assert_eq!((w.file(), w.cleanup(), w.generation()), (Switch::Off, Cleanup::Pending, 2));
    w.wk_reply_held.store(false, Ordering::SeqCst); // A's success arrives now
    assert_eq!(a.join().unwrap().unwrap().removed, Some(0));
    assert_eq!((w.cleanup(), w.generation()), (Cleanup::Pending, 2), "A's late success wrote nothing");
    assert_eq!(m.allow(), Err(CLEANING.to_string()), "On is still refused");
    w.wk_away.store(false, Ordering::SeqCst);
    assert_eq!(removed_of(m.stop_counted()), Some(0));
    assert_eq!((w.cleanup(), w.generation()), (Cleanup::Done, 2), "B's own cleanup ends it");
    assert_eq!(w.asked(), [1, 2, 2]);
}

/// 4. An old cleanup command arriving during a newer `pending` deletes nothing and writes nothing.
#[test]
fn an_old_command_during_a_newer_pending_deletes_and_writes_nothing() {
    let w = World::new(Switch::Off, false);
    w.set(Switch::Off, Cleanup::Pending, 7);
    let m = w.machine();
    let saves = w.saves.load(Ordering::SeqCst);
    assert_eq!(m.serve_cleanup(6, &|| panic!("an old command")), Err(()));
    assert_eq!(m.serve_cleanup(8, &|| panic!("a command from the future")), Err(()));
    assert_eq!((w.cleanup(), w.generation(), w.saves.load(Ordering::SeqCst)), (Cleanup::Pending, 7, saves));
    assert_eq!(m.serve_cleanup(7, &|| Ok(3)), Ok(3));
    assert_eq!(w.cleanup(), Cleanup::Done);
}

/// `describe` never starts a count and never waits: it reads what was completed, for the live run.
#[test]
fn describe_never_starts_a_count() {
    let src = include_str!("../control_mail_sense.rs").split("#[cfg(all(test").next().unwrap();
    let status = src.split("pub fn status() -> Value").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(status.contains("recent_unseen") && !status.contains("count_unseen_now") && !status.contains("fresh_unseen"));
    assert!(status.contains("Switch::On") && status.contains("Cleanup::Done"), "only while on, with nothing owed");
    let count = src.split("fn counted()").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert!(count.contains("count_unseen_now(COUNT_WAIT)"), "the explicit ask has its own short deadline");
    assert_eq!(COUNT_WAIT, std::time::Duration::from_secs(1));
    assert_eq!(count_spec().name, COUNT);
}

// ---- the real file ------------------------------------------------------------------------------

use state::{DirOps, Read, WriteError};

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("yantrik-mail-state-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn st(switch: Switch, cleanup: Cleanup, generation: u64) -> State {
    State { switch, cleanup, generation }
}

fn put(path: &std::path::Path, s: &State) {
    state::write(path, s, &DirOps::default()).unwrap();
}

/// A machine over a store, a fake service and clock, and a cleaner that counts its requests and commits as the
/// worker does.
fn over(store: Box<dyn Store>, w: &World, asked: &Arc<Mutex<Vec<u64>>>) -> Machine {
    struct Commit(Arc<Mutex<Vec<u64>>>);
    impl Cleaner for Commit {
        fn run(&self, g: u64, m: &Machine) -> Result<usize, ()> {
            self.0.lock().unwrap().push(g);
            m.serve_cleanup(g, &|| Ok(2))
        }
    }
    Machine::new(
        store,
        Box::new(Svc {
            enabled: w.enabled.clone(),
            log: w.log.clone(),
            describes: w.describes.clone(),
            takes_then_loses: w.takes_then_loses.clone(),
            refuses: w.refuses.clone(),
            describe_down: w.describe_down.clone(),
            order: w.order.clone(),
        }),
        Box::new(Clk { running: w.running.clone(), log: w.log.clone() }),
        Box::new(FakeMode(w.bypass.clone())),
        Box::new(Commit(asked.clone())),
    )
}

/// A store whose directory cannot be opened, or whose flush fails (as a directory in the way or a full disk would).
/// `skip`: how many flushes succeed before `sync_fails` takes effect.
fn failing(path: std::path::PathBuf, open_fails: bool, sync_fails: Arc<AtomicBool>, skip: usize) -> Box<dyn Store> {
    let flushes = Arc::new(AtomicUsize::new(0));
    Box::new(state::File::with_ops(
        path,
        DirOps {
            open: Box::new(move |d| if open_fails { Err(std::io::Error::other("cannot open the directory")) } else { std::fs::File::open(d) }),
            sync: Box::new(move |f| {
                if sync_fails.load(Ordering::SeqCst) && flushes.fetch_add(1, Ordering::SeqCst) >= skip {
                    Err(std::io::Error::other("flush failed"))
                } else {
                    f.sync_all()
                }
            }),
        },
    ))
}

/// 1. The state file cannot be read at start; it becomes readable; an unrelated save of the settings happens: the
/// state file is byte for byte what it was, `pending` included. The settings never write this file.
#[test]
fn a_recovered_state_file_is_never_overwritten_by_anything_but_this_machine() {
    let d = dir("recovered");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::Off, Cleanup::Pending, 3));
    let before = std::fs::read(&path).unwrap();
    // It cannot be read: a directory stands where the file is.
    let held = d.join("held");
    std::fs::rename(&path, &held).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert_eq!(state::read(&path), Read::Unreadable);
    let file = state::File::new(path.clone());
    assert_eq!(file.load(), Loaded::Unreadable, "unreadable is not absent: no default is made up over it");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&held, &path).unwrap();
    // The person saves an unrelated preference: the settings code writes the settings file, never this one.
    let settings = include_str!("../wire/settings.rs").split("#[cfg(test)]").next().unwrap();
    assert_eq!(settings.matches("mail_sense_state_path").count(), 1, "the path is defined there and used nowhere in the settings code");
    assert!(!settings.contains("pub mail_sense") && !settings.contains("raw_text"), "no legacy key, no migration");
    std::fs::write(d.join("settings.yaml"), "dark_mode: true\n").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), before, "byte for byte what it was");
    assert_eq!(file.load(), Loaded::Valid(st(Switch::Off, Cleanup::Pending, 3)));
}

/// 1 (round 4). No file is off, nothing owed, generation 0, and reading never writes: not `load`, not `mirror()`,
/// not `status`'s state, not the count, not the pump's gate. A fresh install owes nothing.
#[test]
fn reading_never_writes_and_a_fresh_install_owes_nothing() {
    let d = dir("pure-read");
    let path = d.join("mail_sense_state.json");
    let file = state::File::new(path.clone());
    for _ in 0..3 {
        assert_eq!(file.load(), Loaded::Valid(State::FRESH));
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing was made");
    let w = World::new(Switch::Off, false);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    assert_eq!((m.mirror(), m.readable(), m.pending(), m.cleanup_due()), (Switch::Off, true, false, false));
    m.settle_at_start();
    assert!(asked.lock().unwrap().is_empty(), "a fresh install is not swept");
    assert!(w.log().is_empty() && !path.exists(), "and nothing is written until something changes");
    assert_eq!(removed_of(m.stop_counted()), Some(0));
    assert!(!path.exists());
    // The legacy key and its machinery are gone.
    let src = include_str!("../control_mail_sense/state.rs");
    assert!(!src.contains("migrate") && !src.contains("serde_yaml"));
}

/// 1 (round 4, the barrier). A reader paused after it read cannot change what a stop wrote: reads write nothing,
/// so the state a stop saved is the state that is there when the reader resumes.
#[test]
fn a_paused_reader_cannot_change_what_a_stop_wrote() {
    let d = dir("paused-reader");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    struct Paused {
        inner: state::File,
        entered: Arc<AtomicBool>,
        go: Arc<AtomicBool>,
        first: AtomicBool,
    }
    impl Store for Paused {
        fn load(&self) -> Loaded {
            let seen = self.inner.load();
            // Only the reader's first read pauses (after it has read, before it returns).
            if self.first.swap(false, Ordering::SeqCst) {
                self.entered.store(true, Ordering::SeqCst);
                while !self.go.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            seen
        }
        fn save(&self, s: &State) -> Result<(), String> {
            self.inner.save(s)
        }
    }
    let (entered, go) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = Arc::new(over(Box::new(Paused { inner: state::File::new(path.clone()), entered: entered.clone(), go: go.clone(), first: AtomicBool::new(true) }), &w, &asked));
    let reader = {
        let m = m.clone();
        std::thread::spawn(move || m.mirror())
    };
    while !entered.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(removed_of(m.stop_counted()), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
    go.store(true, Ordering::SeqCst);
    assert_eq!(reader.join().unwrap(), Switch::On, "the reader saw what it read");
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)), "and changed nothing");
    assert_eq!(*asked.lock().unwrap(), [1]);
}

/// 2. The write of `off` + `pending` fails: the file is unchanged, the worker gets no request, admission stays as
/// it was, the action says so.
#[test]
fn a_write_that_fails_changes_nothing_on_disk_and_asks_nothing() {
    let d = dir("write-fails");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let before = std::fs::read(&path).unwrap();
    std::fs::create_dir(path.with_extension("tmp")).unwrap(); // the temporary file cannot be made
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    assert!(m.stop().is_err(), "the action says so");
    assert_eq!(std::fs::read(&path).unwrap(), before, "the file is unchanged");
    assert!(asked.lock().unwrap().is_empty(), "the worker got no request");
    assert_eq!(m.mirror(), Switch::On, "admission is as it was: still on, nothing owed");
}

/// 3. The directory cannot be opened: it is opened before anything is staged, so nothing is written, nothing is
/// asked, and the worker's next tick removes nothing.
#[test]
fn a_directory_that_cannot_be_opened_writes_nothing_and_the_next_tick_removes_nothing() {
    let d = dir("dir-open");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let before = std::fs::read(&path).unwrap();
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(failing(path.clone(), true, Arc::new(AtomicBool::new(false)), 0), &w, &asked);
    assert!(m.stop().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing was staged or renamed");
    assert!(!path.with_extension("tmp").exists());
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(m.serve_pending(|| panic!("nothing is owed: the next tick removes nothing")), None);
    assert_eq!(m.mirror(), Switch::On, "admission is as it was");
}

/// 3. The flush fails after the rename: the new state is on disk but not certain. The action says so, no cleanup
/// is asked, no clock runs, the worker's next tick removes nothing; and when a later flush succeeds the state is
/// certain and the removal is admitted.
#[test]
fn a_flush_that_fails_after_the_rename_is_not_certain_until_a_later_flush_succeeds() {
    let d = dir("flush-fails");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::On, Cleanup::Done, 0));
    let flush_fails = Arc::new(AtomicBool::new(true));
    let w = World::new(Switch::On, true);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let m = over(failing(path.clone(), false, flush_fails.clone(), 1), &w, &asked);
    m.settle_at_start();
    w.running.store(true, Ordering::SeqCst);
    // The first save is `turning_off` (ignored if it fails): the stop's own write of `off` + `pending` is the one
    // that matters; it fails after the rename.
    assert!(m.stop().is_err(), "the action says so");
    assert!(asked.lock().unwrap().is_empty(), "no cleanup is asked");
    assert!(!w.running.load(Ordering::SeqCst), "no clock");
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Pending, 1)), "it is in place");
    assert_eq!(m.mirror(), Switch::Off);
    assert!(!m.readable() && m.unusable_word() == "unsure", "but nothing is certain");
    assert_eq!(m.allow(), Err(UNSURE.to_string()));
    assert_eq!(m.serve_pending(|| panic!("not certain: nothing is removed")), None, "the worker's next tick");
    assert_eq!(m.serve_cleanup(1, &|| panic!("not certain: nothing is removed")), Err(()));
    assert!(asked.lock().unwrap().is_empty());
    // A later flush succeeds: certain, and the removal is admitted.
    flush_fails.store(false, Ordering::SeqCst);
    assert_eq!(m.serve_pending(|| Ok(2)), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
}

/// The reading is strict: an unknown word, a missing or null field, a field it does not know, or not this format
/// at all is unreadable, never "absent".
#[test]
fn the_state_file_is_read_strictly() {
    let d = dir("strict");
    let path = d.join("mail_sense_state.json");
    assert_eq!(state::read(&path), Read::Absent);
    for (name, body) in [
        ("unknown switch", r#"{"switch":"maybe","cleanup":"done","generation":0}"#),
        ("empty switch", r#"{"switch":"","cleanup":"done","generation":0}"#),
        ("unknown cleanup", r#"{"switch":"off","cleanup":"","generation":0}"#),
        ("missing generation", r#"{"switch":"off","cleanup":"done"}"#),
        ("null cleanup", r#"{"switch":"off","cleanup":null,"generation":0}"#),
        ("a field it does not know", r#"{"switch":"off","cleanup":"done","generation":0,"x":1}"#),
        ("not this format", "switch: off"),
        ("empty", ""),
    ] {
        std::fs::write(&path, body).unwrap();
        assert_eq!(state::read(&path), Read::Unreadable, "{name}");
    }
    put(&path, &st(Switch::TurningOff, Cleanup::Pending, u64::MAX));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::TurningOff, Cleanup::Pending, u64::MAX)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

/// 6. A crash between the temporary file and the rename leaves the old file whole; the next write replaces it.
#[test]
fn a_crash_between_the_temporary_file_and_the_rename_leaves_the_old_file_whole() {
    let d = dir("crash");
    let path = d.join("mail_sense_state.json");
    put(&path, &st(Switch::Off, Cleanup::Pending, 2));
    std::fs::write(path.with_extension("tmp"), r#"{"switch":"on","cleanup":"do"#).unwrap(); // half-written, never renamed
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Pending, 2)));
    put(&path, &st(Switch::Off, Cleanup::Done, 2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 2)));
    assert!(!path.with_extension("tmp").exists());
}

/// 7. The whole flow against the real file: a stop saves `off` + `pending` + the next generation in one write and
/// the worker's commit alone writes `done`; a pending marker left by a crash is retried at start, locally.
#[test]
fn the_machine_over_the_real_file_follows_the_same_flow() {
    let d = dir("flow");
    let path = d.join("mail_sense_state.json");
    let w = World::new(Switch::Off, false);
    let asked = Arc::new(Mutex::new(Vec::<u64>::new()));
    let m = over(Box::new(state::File::new(path.clone())), &w, &asked);
    m.settle_at_start();
    assert!(asked.lock().unwrap().is_empty() && !path.exists());
    assert_eq!(m.allow(), Ok(Switch::On));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::On, Cleanup::Done, 0)));
    assert_eq!(removed_of(m.stop_counted()), Some(2));
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 1)));
    assert_eq!(*asked.lock().unwrap(), [1]);
    // A crash left it pending: the next start retries, locally.
    put(&path, &st(Switch::Off, Cleanup::Pending, 5));
    let calls = w.describes.load(Ordering::SeqCst);
    over(Box::new(state::File::new(path.clone())), &w, &asked).settle_at_start();
    assert_eq!(*asked.lock().unwrap(), [1, 5]);
    assert_eq!(state::read(&path), Read::Valid(st(Switch::Off, Cleanup::Done, 5)));
    assert_eq!(w.describes.load(Ordering::SeqCst), calls, "the service was not called");
}
