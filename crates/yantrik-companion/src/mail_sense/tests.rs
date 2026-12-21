//! The door over a fake service: no network, no real service.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use yantrik_brain::agenda::Switches;
use yantrik_ipc_contracts::email::{method, MailAuth, MailSender, MailSignal};

use super::*;

const NOW: f64 = 1_800_000_000.0;
const ON: Switches = Switches { private: false, enabled: true };
const MARK: &str = "ZZMARKERZZ";

/// The seam is one per process: the tests that use it take turns.
static TURN: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct State {
    enabled: bool,
    pending: Vec<MailSignal>,
    /// What the next sync adds to `pending`.
    arrives: Vec<MailSignal>,
    calls: Vec<String>,
    delay: Duration,
    fail: Vec<&'static str>,
    status: &'static str,
}

#[derive(Clone)]
struct Svc(Arc<Mutex<State>>);

fn mail(uid: u32) -> MailSignal {
    MailSignal {
        kind: "mail.new".into(),
        id: format!("mail/{MARK}-acct/INBOX/7/{uid}"),
        account: format!("{MARK}-acct"),
        mailbox: "INBOX".into(),
        uidvalidity: 7,
        uid,
        message_id: format!("<{MARK}{uid}@x>"),
        thread_id: format!("t{uid}"),
        from: format!("{MARK}@example.com"),
        to: vec![format!("{MARK}.me@example.com")],
        subject: format!("{MARK} subject"),
        received_at: NOW as i64 - 30,
        sender: MailSender::Stranger,
        authenticated: MailAuth::Unknown,
        list_mail: false,
        has_attachments: false,
        needs_review: false,
    }
}

impl Svc {
    fn new(pending: Vec<MailSignal>) -> Svc {
        Svc(Arc::new(Mutex::new(State { enabled: true, pending, status: "ok", ..State::default() })))
    }
    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.clone()
    }
    fn count(&self, m: &str) -> usize {
        self.calls().iter().filter(|c| *c == m).count()
    }
    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.lock().unwrap());
    }
    fn pending(&self) -> usize {
        self.0.lock().unwrap().pending.len()
    }
    fn install(&self) {
        let me = self.clone();
        seam::install(Arc::new(move |m, p, _| me.answer(m, p)));
    }
    fn answer(&self, m: &str, p: Value) -> Result<Value, String> {
        let delay = {
            let mut s = self.0.lock().unwrap();
            s.calls.push(m.to_string());
            s.delay
        };
        std::thread::sleep(delay);
        let mut s = self.0.lock().unwrap();
        if s.fail.contains(&m) {
            return Err(format!("{MARK} the service said no"));
        }
        Ok(match m {
            method::ADAPTER_DESCRIBE => json!({
                "system": "mail", "enabled": s.enabled,
                "accounts": [{ "account": format!("{MARK}-acct"), "last_sync": 1_799_999_000i64,
                    "last_error": if s.fail.contains(&"sync") { json!(format!("{MARK} error text")) } else { Value::Null },
                    "vouching": { "profile": format!("{MARK}-a-profile-this-build-does-not-know"), "evidence": MARK } }],
            }),
            method::ADAPTER_SET_ENABLED => {
                s.enabled = p["on"].as_bool().unwrap();
                json!({ "enabled": s.enabled })
            }
            method::SYNC => {
                if !s.enabled {
                    return Ok(json!({ "status": "disabled" }));
                }
                let n = s.arrives.len();
                let add: Vec<_> = s.arrives.drain(..).collect();
                s.pending.extend(add);
                json!({ "status": s.status, "more": false, "new_signals": n })
            }
            method::PENDING => {
                let n = p["limit"].as_u64().unwrap() as usize;
                json!({ "signals": s.pending.iter().take(n).collect::<Vec<_>>() })
            }
            method::ACK => {
                let ids: Vec<String> = serde_json::from_value(p["identities"].clone()).unwrap();
                let before = s.pending.len();
                s.pending.retain(|x| !ids.contains(&x.id));
                json!({ "acked": before - s.pending.len() })
            }
            _ => panic!("not an adapter method"),
        })
    }
}

/// The calls as the clock makes them: into the run that is current.
fn sync_once() -> SyncOutcome {
    super::sync_once(current_run(), &|| true)
}

fn pump_once(c: &Connection, now: f64, sw: Switches) -> PumpOutcome {
    super::pump_once(current_run(), c, now, sw)
}

fn turn() -> std::sync::MutexGuard<'static, ()> {
    let g = TURN.lock().unwrap_or_else(|e| e.into_inner());
    seam::remove();
    forget();
    g
}

fn mem() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    yantrik_brain::ingest::migrate(&c).unwrap();
    c
}

fn agenda(c: &Connection) -> i64 {
    c.query_row("SELECT COUNT(*) FROM agenda", [], |r| r.get(0)).unwrap()
}

/// 6. The pump is given a connection and never opens one; `sync_once` takes none; on a disabled
/// adapter `sync_once` calls `describe` and nothing else; the pump never calls `sync`.
#[test]
fn the_pump_never_syncs_and_a_disabled_sync_asks_only_describe() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1)]);
    svc.install();
    let c = mem();
    let r = pump_once(&c, NOW, ON);
    assert_eq!((r.stop, r.taken, r.acked), (PumpStop::Empty, 1, 1));
    assert_eq!(svc.count(method::SYNC), 0, "the pump never calls sync");
    let src = include_str!("../mail_sense.rs").split("#[cfg(test)]").next().unwrap();
    assert!(src.contains("pub fn sync_once(run: u64") && src.contains("pub fn pump_once(run: u64, conn: &Connection"));
    assert!(!src.contains("Connection::open"), "this file opens no connection");
    svc.set(|s| {
        s.enabled = false;
        s.calls.clear();
    });
    assert_eq!(sync_once(), SyncOutcome::Off);
    assert_eq!(svc.calls(), [method::ADAPTER_DESCRIBE], "describe and nothing else");
    seam::remove();
}

/// 7. A service holding 120 signals: the start sets the flag; two ticks take 100 and 20; a sync that
/// finishes while a pump runs is pumped at the next tick (the flag is taken before the pump).
#[test]
fn sync_then_pump_takes_everything_in_batches_and_a_sync_during_a_pump_is_not_lost() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.set(|s| s.arrives = (0..120).map(mail).collect());
    svc.install();
    let c = mem();
    let wake = Wake::new();
    wake.raise(); // the clock's start
    assert_eq!(sync_once(), SyncOutcome::Synced { more: false, new_signals: 120 });
    wake.after_sync(SyncOutcome::Synced { more: false, new_signals: 120 });
    let mut tick = |expect_taken: usize| {
        assert!(wake.take(), "the flag was set");
        let r = pump_once(&c, NOW, ON);
        wake.after_pump(&r);
        assert_eq!(r.taken, expect_taken);
        r
    };
    assert_eq!(tick(100).stop, PumpStop::Budget);
    assert_eq!(tick(20).stop, PumpStop::Empty);
    assert!(!wake.is_raised(), "an Empty pump leaves the flag clear");
    assert_eq!(agenda(&c), 120, "one entry for each thread");
    assert_eq!(svc.pending(), 0);
    // A sync that finishes while a pump runs: the flag was taken first, so the sync's flag survives
    // the pump's own `Empty`, and the next tick takes what arrived.
    wake.raise();
    assert!(wake.take());
    let r = pump_once(&c, NOW, ON); // nothing is waiting yet
    assert_eq!((r.taken, r.stop), (0, PumpStop::Empty));
    svc.set(|s| s.arrives = vec![mail(500)]);
    let s = sync_once(); // ends while that pump is still running
    wake.after_sync(s);
    wake.after_pump(&r);
    assert!(wake.is_raised(), "a sync that finished meanwhile is not lost");
    assert!(wake.take());
    assert_eq!(pump_once(&c, NOW, ON).taken, 1);
    seam::remove();
}

/// 8. After a restart with nothing new: three signals taken before and not acknowledged are offered
/// again on the first tick and acknowledged, though the sync said `new_signals: 0`.
#[test]
fn a_restart_with_nothing_new_still_settles_what_was_taken_and_not_acknowledged() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1), mail(2), mail(3)]);
    svc.install();
    let c = mem();
    // The earlier run took them (they are in the agenda) and crashed before it acknowledged.
    svc.set(|s| s.enabled = true);
    let before = pump_on_drop_ack(&svc, &c);
    assert_eq!(before, 3);
    assert_eq!(svc.pending(), 3);
    forget(); // the restart: a new process holds no carry, and finds them by asking
    let wake = Wake::new();
    wake.raise(); // the start
    let s = sync_once();
    assert_eq!(s, SyncOutcome::Synced { more: false, new_signals: 0 });
    wake.after_sync(s);
    assert!(wake.take());
    let r = pump_once(&c, NOW + 60.0, ON);
    assert_eq!((r.taken, r.acked, r.stop), (3, 3, PumpStop::Empty));
    assert_eq!(svc.pending(), 0);
    seam::remove();
}

/// A pump whose acknowledgement is lost: it takes and the service keeps everything.
fn pump_on_drop_ack(svc: &Svc, c: &Connection) -> usize {
    svc.set(|s| s.fail.push("email.ack"));
    let r = pump_once(c, NOW, ON);
    svc.set(|s| s.fail.clear());
    assert_eq!(r.stop, PumpStop::Failed);
    r.taken
}

/// 9. Every call takes 0.9 s, on every tick: each pump returns by its deadline, and three ticks settle the
/// first batch and reach the second (the acknowledgement is never starved).
#[test]
fn the_whole_pump_is_bounded_and_slow_calls_still_settle_batch_after_batch() {
    let _t = turn();
    let svc = Svc::new((0..60).map(mail).collect());
    svc.set(|s| s.delay = Duration::from_millis(900));
    svc.install();
    let c = mem();
    let wake = Wake::new();
    let mut taken = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        let r = pump_once(&c, NOW, ON);
        assert!(t.elapsed() < Duration::from_millis(2500), "took {:?}", t.elapsed());
        assert!(matches!(r.stop, PumpStop::Deadline | PumpStop::Empty), "{r:?}");
        assert_eq!(r.taken, r.acked, "nothing is taken that is not acknowledged");
        wake.after_pump(&r);
        taken.push(r.taken);
    }
    assert_eq!(taken[0], 50, "the first tick settles the first batch");
    assert_eq!(taken.iter().sum::<usize>(), 60, "and the second is reached: {taken:?}");
    assert_eq!(svc.pending(), 0);
    assert_eq!(svc.count(method::ADAPTER_DESCRIBE), 0, "the pump asks no describe");
    seam::remove();
}

/// 1 (round 2). The mail service is started by the three places that may start it, and never by the pump.
#[test]
fn the_service_is_started_by_the_switch_the_settling_and_the_clock_and_never_by_the_pump() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1)]);
    svc.set(|s| s.enabled = false);
    let up = Arc::new(AtomicBool::new(false));
    let starts = Arc::new(AtomicUsize::new(0));
    let (u, n) = (up.clone(), starts.clone());
    // While the service is down every call fails; `ensure` brings it up.
    let me = svc.clone();
    let u2 = up.clone();
    seam::install(Arc::new(move |m, p, _| if u2.load(Ordering::SeqCst) { me.answer(m, p) } else { Err("down".into()) }));
    seam::set_ensure(Some(Arc::new(move || {
        n.fetch_add(1, Ordering::SeqCst);
        u.store(true, Ordering::SeqCst);
        Ok(())
    })));
    let cold = || {
        up.store(false, Ordering::SeqCst);
        starts.store(0, Ordering::SeqCst);
    };
    cold();
    assert_eq!(set_enabled(true), Ok(true));
    assert_eq!(starts.load(Ordering::SeqCst), 1, "the switch's action starts it");
    cold();
    assert_eq!(is_enabled(), Ok(true));
    assert_eq!(starts.load(Ordering::SeqCst), 1, "so does the settling at start");
    cold();
    assert!(matches!(sync_once(), SyncOutcome::Synced { .. }));
    assert_eq!(starts.load(Ordering::SeqCst), 1, "and the clock before a sync");
    cold();
    let c = mem();
    let r = pump_once(&c, NOW, ON);
    assert_eq!((r.stop, starts.load(Ordering::SeqCst)), (PumpStop::Failed, 0), "the pump with the service down fails at once and starts nothing");
    seam::remove();
}

/// 4 (round 2). After the first good sync `stats()` holds that sync's time; a pump whose calls fail sets trouble.
#[test]
fn stats_after_a_sync_are_that_syncs_and_a_failed_pump_sets_trouble() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.install();
    // The fake's `last_sync` moves with the sync.
    let me = svc.clone();
    let stamp = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let s2 = stamp.clone();
    seam::install(Arc::new(move |m, p, _| {
        let mut v = me.answer(m, p)?;
        if m == method::SYNC {
            s2.store(1_800_000_123, Ordering::SeqCst);
        }
        if m == method::ADAPTER_DESCRIBE {
            let t = s2.load(Ordering::SeqCst);
            v["accounts"][0]["last_sync"] = if t == 0 { Value::Null } else { json!(t) };
        }
        Ok(v)
    }));
    assert!(matches!(sync_once(), SyncOutcome::Synced { .. }));
    assert_eq!(stats().last_sync, Some(1_800_000_123), "this sync's time, not the one before it");
    svc.set(|s| s.fail.push("email.pending"));
    let c = mem();
    pump_once(&c, NOW, ON);
    assert!(stats().trouble, "a pump whose calls fail is trouble");
    seam::remove();
}

/// 5 (round 2). A sync that began before a stop writes nothing when it returns, after a new run began or not.
#[test]
fn a_sync_from_an_earlier_run_writes_no_stats_after_a_stop() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = Arc::new(Mutex::new(rx));
    let entered = Arc::new(AtomicBool::new(false));
    let me = svc.clone();
    let (held, e2) = (rx.clone(), entered.clone());
    seam::install(Arc::new(move |m, p, _| {
        if m == method::SYNC {
            e2.store(true, Ordering::SeqCst);
            let _ = held.lock().unwrap().recv();
        }
        me.answer(m, p)
    }));
    let worker = std::thread::spawn(|| sync_once());
    while !entered.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    forget(); // the stop: the run ends and the cache is emptied
    tx.send(()).unwrap();
    let _ = worker.join().unwrap();
    assert_eq!(stats(), Stats::default(), "what the old run found was dropped");
    seam::remove();
}

/// `go` is asked between the describe and the sync: false reads nothing.
#[test]
fn a_sync_that_is_told_no_between_describe_and_sync_reads_nothing() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.install();
    assert_eq!(super::sync_once(current_run(), &|| false), SyncOutcome::Skipped);
    assert_eq!(svc.count(method::SYNC), 0);
    assert_eq!(svc.count(method::ADAPTER_DESCRIBE), 1);
    seam::remove();
}

/// 10. The Brain switch off: the pump takes and acknowledges nothing and the service still holds its
/// signals (it is not even asked); the sync may run. Private mode likewise.
#[test]
fn with_the_brain_switch_off_the_sync_may_run_and_the_pump_takes_nothing() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1)]);
    svc.install();
    let c = mem();
    assert!(matches!(sync_once(), SyncOutcome::Synced { .. }));
    for sw in [Switches { private: false, enabled: false }, Switches { private: true, enabled: true }] {
        svc.set(|s| s.calls.clear());
        let r = pump_once(&c, NOW, sw);
        assert_eq!((r.stop, r.taken, r.acked), (PumpStop::Switches, 0, 0));
        assert!(svc.calls().is_empty(), "the service was not asked");
        assert_eq!((svc.pending(), agenda(&c)), (1, 0));
        let wake = Wake::new();
        wake.after_pump(&r);
        assert!(wake.is_raised(), "taken for nothing: ask again when the switch is back");
    }
    seam::remove();
}

/// 11. `pending` failing five ticks in a row stops the pumping until the next sync; one success
/// resets the count; a failed sync sets `trouble`; `Restarted` is a sync that did not fail.
#[test]
fn five_failed_pumps_stop_the_asking_until_the_next_sync() {
    let _t = turn();
    let svc = Svc::new(vec![mail(1)]);
    svc.install();
    let c = mem();
    let wake = Wake::new();
    wake.raise();
    svc.set(|s| s.fail.push("email.pending"));
    for n in 1..=5 {
        assert!(wake.take(), "tick {n} pumps");
        let r = pump_once(&c, NOW, ON);
        assert_eq!(r.stop, PumpStop::Failed);
        wake.after_pump(&r);
    }
    assert!(!wake.is_raised(), "five in a row: no more asking");
    wake.after_sync(SyncOutcome::Synced { more: false, new_signals: 0 });
    assert!(wake.is_raised(), "the next sync lets it ask again");
    // One success resets the count.
    svc.set(|s| s.fail.clear());
    let _ = wake.take();
    for _ in 0..4 {
        wake.after_pump(&PumpOutcome { stop: PumpStop::Failed, batches: 0, taken: 0, acked: 0, unreadable: 0 });
    }
    wake.after_pump(&pump_once(&c, NOW, ON));
    wake.after_pump(&PumpOutcome { stop: PumpStop::Failed, batches: 0, taken: 0, acked: 0, unreadable: 0 });
    assert!(wake.take(), "the count was reset by the success");
    // A sync that fails: trouble, and no flag.
    forget();
    svc.set(|s| s.fail.push("email.sync"));
    let s = sync_once();
    assert_eq!(s, SyncOutcome::Failed);
    let w2 = Wake::new();
    w2.after_sync(s);
    assert!(!w2.is_raised() && stats().trouble);
    // Restarted is not Off and not a failure.
    svc.set(|s| {
        s.fail.clear();
        s.status = "restarted";
    });
    let s = sync_once();
    assert_eq!(s, SyncOutcome::Restarted);
    w2.after_sync(s);
    assert!(w2.is_raised());
    seam::remove();
}

/// 13. Nothing private in the stats or the log: an account whose id, address and error text hold a
/// marker, and whose profile this build does not know.
#[test]
fn stats_hold_no_account_address_or_error_text_and_the_log_none_of_them() {
    let _t = turn();
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let subscriber = log_at_info(log.clone());
    let svc = Svc::new(vec![mail(1)]);
    svc.set(|s| s.fail.push("email.sync")); // the error text is on the account, the call fails too
    svc.install();
    let c = mem();
    tracing::subscriber::with_default(subscriber, || {
        assert_eq!(sync_once(), SyncOutcome::Failed);
        svc.set(|s| s.fail.clear());
        assert!(matches!(sync_once(), SyncOutcome::Synced { .. }));
        svc.set(|s| s.fail.push("email.pending"));
        pump_once(&c, NOW, ON);
    });
    let st = stats();
    let said = format!("{st:?}");
    assert!(!said.contains(MARK), "stats: {said}");
    assert_eq!(st.vouching, ["other"]);
    assert_eq!((st.accounts, st.last_sync), (1, Some(1_799_999_000)));
    let logged = String::from_utf8(log.lock().unwrap().clone()).unwrap();
    assert!(!logged.is_empty() && !logged.contains(MARK), "the log: {logged}");
    seam::remove();
}

/// A subscriber at info and above that writes to `sink`.
fn log_at_info(sink: Arc<Mutex<Vec<u8>>>) -> impl tracing::Subscriber + Send + Sync {
    struct Lines(Arc<Mutex<Vec<u8>>>);
    impl tracing::Subscriber for Lines {
        fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
            *m.level() <= tracing::Level::INFO
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, e: &tracing::Event<'_>) {
            struct V<'a>(&'a mut Vec<u8>);
            impl tracing::field::Visit for V<'_> {
                fn record_debug(&mut self, f: &tracing::field::Field, v: &dyn std::fmt::Debug) {
                    use std::io::Write;
                    let _ = write!(self.0, "{}={:?} ", f.name(), v);
                }
            }
            let mut line = Vec::new();
            e.record(&mut V(&mut line));
            self.0.lock().unwrap().extend_from_slice(&line);
            self.0.lock().unwrap().push(b'\n');
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    Lines(sink)
}

/// The switch itself: set, and describe.
#[test]
fn the_switch_is_the_services_and_its_answer_is_what_it_holds() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.set(|s| s.enabled = false);
    svc.install();
    assert_eq!(is_enabled(), Ok(false));
    assert_eq!(set_enabled(true), Ok(true));
    assert_eq!(is_enabled(), Ok(true));
    svc.set(|s| s.fail.push("email.adapter_set_enabled"));
    assert_eq!(set_enabled(false), Err(()));
    seam::remove();
}

/// 6 (round 3). Slow calls AND a database held by another writer into every tick: three ticks settle the
/// first batch and reach the second, and no tick is longer than its limit plus one call.
#[test]
fn a_held_database_and_slow_calls_still_settle_the_first_batch_and_reach_the_second() {
    let _t = turn();
    let svc = Svc::new((0..60).map(mail).collect());
    svc.set(|s| s.delay = Duration::from_millis(900));
    svc.install();
    let dir = std::env::temp_dir().join(format!("yantrik-mail-sense-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("agenda.db");
    let c = Connection::open(&path).unwrap();
    c.busy_timeout(Duration::from_secs(5)).unwrap(); // the worker's own wait is longer than a tick
    yantrik_brain::ingest::migrate(&c).unwrap();
    for tick in 0..3 {
        // Another writer holds the database until 1.06 s into the tick.
        let held = Connection::open(&path).unwrap();
        held.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let started = Instant::now();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1060));
            held.execute_batch("COMMIT").unwrap();
        });
        let r = pump_once(&c, NOW, ON);
        let took = started.elapsed();
        release.join().unwrap();
        assert!(took < PUMP_DEADLINE + PUMP_CALL, "tick {tick} took {took:?}");
        eprintln!("tick {tick}: {r:?} carried {}", carried());
        assert_ne!(r.stop, PumpStop::Failed, "tick {tick}: {r:?}");
    }
    assert_eq!(svc.pending(), 10, "the first batch is settled");
    assert_eq!(agenda(&c), 60, "and the second was reached (taken)");
    assert_eq!(c.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap(), 5000, "the worker's own wait is put back");
    seam::remove();
    let _ = std::fs::remove_dir_all(&dir);
}

/// 6 (round 3). The carry is acknowledged before `pending`, waits under the gates, and is emptied by
/// `forget()` and by a sync that answers `Restarted` or `Off`.
#[test]
fn the_carry_is_acknowledged_first_waits_under_the_gates_and_is_emptied_on_a_reset() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let c = mem();
    let carry_three = |svc: &Svc, c: &Connection| {
        // A tick that takes and cannot acknowledge: the ack is lost.
        svc.set(|s| s.fail.push("email.ack"));
        let r = pump_once(c, NOW, ON);
        svc.set(|s| s.fail.clear());
        assert_eq!((r.stop, r.taken, r.acked), (PumpStop::Failed, 3, 0));
        assert_eq!(carried(), 3);
    };
    carry_three(&svc, &c);
    // Private mode and the Brain switch: the adapter is asked nothing, the carry waits.
    svc.set(|s| s.calls.clear());
    for sw in [Switches { private: true, enabled: true }, Switches { private: false, enabled: false }] {
        assert_eq!(pump_once(&c, NOW, sw).stop, PumpStop::Switches);
        assert_eq!((carried(), svc.calls().len()), (3, 0));
    }
    // The next tick acknowledges it first, then asks pending.
    let r = pump_once(&c, NOW + 60.0, ON);
    assert_eq!((r.stop, svc.pending(), carried()), (PumpStop::Empty, 0, 0));
    let order = svc.calls();
    assert_eq!(order[0], method::ACK, "the carry is settled before pending is asked: {order:?}");
    // forget() empties it.
    svc.set(|s| s.pending = (10..13).map(mail).collect());
    carry_three(&svc, &c);
    forget();
    assert_eq!(carried(), 0);
    // A sync that answers Restarted or Off empties it too.
    for (status, enabled) in [("restarted", true), ("ok", false)] {
        svc.set(|s| {
            s.pending = (20..23).map(mail).collect();
            s.enabled = true;
            s.status = "ok";
        });
        carry_three(&svc, &c);
        svc.set(|s| {
            s.status = status;
            s.enabled = enabled;
        });
        let _ = sync_once();
        assert_eq!(carried(), 0, "{status}");
    }
    seam::remove();
}

/// 4 (round 3). A refresh that fails says so: the sync read, and `trouble` is set.
#[test]
fn a_refresh_that_fails_sets_trouble() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    let me = svc.clone();
    let described = Arc::new(AtomicUsize::new(0));
    let d2 = described.clone();
    seam::install(Arc::new(move |m, p, _| {
        if m == method::ADAPTER_DESCRIBE && d2.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err("the refresh failed".into());
        }
        me.answer(m, p)
    }));
    assert!(matches!(sync_once(), SyncOutcome::Synced { .. }), "the sync itself read");
    assert!(stats().trouble);
    seam::remove();
}

/// 5 (round 3). A stop between the clock's admission and the door: the run it was admitted into is
/// the one it writes for, so the emptied cache stays empty and a new run's stats are untouched.
#[test]
fn a_call_admitted_before_a_stop_writes_into_no_later_run() {
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.install();
    let admitted = current_run();
    forget(); // the stop, between admission and the door
    assert_eq!(super::sync_once(admitted, &|| false), SyncOutcome::Skipped);
    assert_eq!(stats(), Stats::default(), "the emptied cache stays empty");
    // A new run fills it; the old call returning later changes nothing of it.
    let fresh = current_run();
    assert!(matches!(super::sync_once(fresh, &|| true), SyncOutcome::Synced { .. }));
    let before = stats();
    assert_eq!(before.accounts, 1);
    assert_eq!(super::sync_once(admitted, &|| false), SyncOutcome::Skipped);
    assert_eq!(stats(), before, "an earlier run's call touches nothing of the new one");
    let c = mem();
    super::pump_once(admitted, &c, NOW, ON);
    assert_eq!(stats(), before, "nor does an earlier run's pump");
    seam::remove();
}

/// 5 (round 3). The stop waits as long as a sync can take, and the constant says so.
#[test]
fn the_stop_waits_as_long_as_a_sync_can_take() {
    assert_eq!(SYNC_BOUND, SYNC_TIMEOUT * SYNC_CALLS + ENSURE_BOUND);
}
