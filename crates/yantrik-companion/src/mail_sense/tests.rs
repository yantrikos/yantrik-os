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
            method::TEXT_FOR_JUDGE => match p["key"].as_str().unwrap() {
                "fail" => return Err(format!("{MARK} the mail server said no")),
                "gone" => json!({ "status": "gone" }),
                "off" => json!({ "status": "disabled" }),
                "odd" => json!({ "status": "something this build does not know" }),
                _ => json!({ "status": "text", "subject": format!("{MARK} subject"), "body": format!("{MARK} body"), "cut": true }),
            },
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

/// A database file of the test's own, as production's (`wal`) or the older journal.
fn file_db(name: &str, wal: bool) -> (std::path::PathBuf, Connection) {
    let dir = std::env::temp_dir().join(format!("yantrik-mail-sense-{}-{name}-{wal}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("agenda.db");
    let c = Connection::open(&path).unwrap();
    if wal {
        c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0)).unwrap();
    }
    c.busy_timeout(Duration::from_secs(5)).unwrap(); // the worker's own wait is longer than a tick
    yantrik_brain::ingest::migrate(&c).unwrap();
    (path, c)
}

/// Another connection takes the write lock (and, in the journal mode, the readers' too), says so, and gives
/// it back when told or after `hold` if there is one.
fn hold_writer(path: &std::path::Path, hold: Option<Duration>) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let path = path.to_path_buf();
    let t = std::thread::spawn(move || {
        let held = Connection::open(path).unwrap();
        held.execute_batch("BEGIN EXCLUSIVE").unwrap();
        ready_tx.send(()).unwrap();
        match hold {
            Some(d) => std::thread::sleep(d),
            None => {
                let _ = go_rx.recv();
            }
        }
        held.execute_batch("COMMIT").unwrap();
    });
    ready_rx.recv().unwrap();
    (go_tx, t)
}

/// What a tick may take: the deadline, one call, and a second of room for a loaded machine.
const TICK_LIMIT: Duration = Duration::from_secs(4);

/// 6 (round 4). A database held for the whole tick: the take gives up at the deadline, takes nothing, asks
/// nothing more, and the next tick, with the database free, settles everything. In the journal mode and in
/// WAL, as production is.
#[test]
fn a_database_held_for_the_whole_tick_costs_a_tick_and_nothing_is_lost() {
    let _t = turn();
    for wal in [true, false] {
        let svc = Svc::new((0..60).map(mail).collect());
        svc.install();
        let (path, c) = file_db("held", wal);
        let (release, writer) = hold_writer(&path, None);
        let started = Instant::now();
        let r = pump_once(&c, NOW, ON);
        let took = started.elapsed();
        release.send(()).unwrap();
        writer.join().unwrap();
        assert!(took < TICK_LIMIT, "wal={wal}: took {took:?}");
        assert_eq!((r.stop, r.taken, r.acked), (PumpStop::Deadline, 0, 0), "wal={wal}");
        assert_eq!(svc.calls(), ["email.pending"], "wal={wal}: asked for the batch, took nothing, acknowledged nothing");
        assert_eq!((carried(), agenda(&c)), (0, 0));
        settle(&svc, &c, 8, 60);
        assert_eq!((svc.pending(), agenda(&c), carried()), (0, 60, 0), "wal={wal}");
        assert_eq!(c.query_row("PRAGMA busy_timeout", [], |r| r.get::<_, i64>(0)).unwrap(), 5000, "the worker's own wait is put back");
        seam::remove();
    }
}

/// 6 (round 4). In the journal mode a reader held for the tick makes the commit wait: the wait ends at the
/// deadline too, and nothing is half taken.
#[test]
fn a_reader_held_in_the_journal_mode_cannot_stretch_the_commit_past_the_deadline() {
    let _t = turn();
    let svc = Svc::new((0..5).map(mail).collect());
    svc.install();
    let (path, c) = file_db("reader", false);
    let reader = Connection::open(&path).unwrap();
    reader.execute_batch("BEGIN; SELECT COUNT(*) FROM agenda;").unwrap();
    let started = Instant::now();
    let r = pump_once(&c, NOW, ON);
    let took = started.elapsed();
    reader.execute_batch("COMMIT").unwrap();
    assert!(took < TICK_LIMIT, "took {took:?}");
    assert_eq!((r.stop, r.taken, r.acked), (PumpStop::Deadline, 0, 0));
    assert_eq!((agenda(&c), svc.pending()), (0, 5), "nothing half taken");
    settle(&svc, &c, 8, 5);
    assert_eq!((svc.pending(), agenda(&c), carried()), (0, 5, 0));
    seam::remove();
}

/// Ticks with the database free until everything is settled, at most `most` of them. What must hold on any
/// machine, however fast its disk: a tick that begins holding a carry acknowledges it before it asks `pending`,
/// and nothing is acknowledged that is not in the agenda.
fn settle(svc: &Svc, c: &Connection, most: usize, total: usize) {
    for tick in 0..most {
        if svc.pending() == 0 && carried() == 0 {
            return;
        }
        let owed = carried();
        svc.set(|s| s.calls.clear());
        let r = pump_once(c, NOW + 60.0 + tick as f64, ON);
        let calls = svc.calls();
        if owed > 0 {
            assert_eq!(calls[0], "email.ack", "tick {tick}: a carry is acknowledged before pending is asked: {calls:?}");
        }
        assert!(c.query_row("SELECT COUNT(*) FROM signals_taken", [], |r| r.get::<_, i64>(0)).unwrap() as usize >= total - svc.pending(), "tick {tick}: {r:?}: nothing is acknowledged that was not taken");
    }
    assert!(svc.pending() == 0 && carried() == 0, "settled within {most} ticks");
}

/// 6 (round 3, 4, 5). Slow calls and a take that gets the database late. Whatever the machine: everything the
/// first tick took is acknowledged or carried, and the following ticks settle all of it, the carry first.
/// The times only give the situation room (calls 0.3 s, the database freed 1.5 s in); nothing asserts the
/// split between taken, acknowledged and carried, which depends on how fast the disk is.
#[test]
fn a_late_take_is_acknowledged_or_carried_and_the_following_ticks_settle_all_of_it() {
    let _t = turn();
    for wal in [true, false] {
        let svc = Svc::new((0..60).map(mail).collect());
        svc.set(|s| s.delay = Duration::from_millis(300));
        svc.install();
        let (path, c) = file_db("late", wal);
        let (_unused, writer) = hold_writer(&path, Some(Duration::from_millis(1500)));
        let r = pump_once(&c, NOW, ON);
        writer.join().unwrap();
        assert_eq!(r.taken, r.acked + carried(), "wal={wal}: nothing taken is lost: {r:?}");
        svc.set(|s| s.delay = Duration::ZERO);
        settle(&svc, &c, 8, 60);
        assert_eq!((svc.pending(), agenda(&c), carried()), (0, 60, 0), "wal={wal}");
        seam::remove();
    }
}

/// 1 (round 5). A take that is waiting for the database when a reset lands writes nothing: not the agenda, not
/// `signals_taken`, not the evidence, nothing acknowledged, nothing carried, whatever the reset (`Restarted`,
/// `Off`, `forget()`) and whenever the writer lets go. The test waits on the busy handler itself (a counter),
/// not on the clock.
#[test]
fn a_take_waiting_for_the_database_writes_nothing_after_a_reset() {
    let _t = turn();
    for reset in ["restarted", "off", "forget"] {
        let svc = Svc::new((0..3).map(mail).collect());
        svc.install();
        let (path, c) = file_db("blocked", true);
        let (release, writer) = hold_writer(&path, None);
        let waits = yantrik_kernel::busy_waits();
        let run = current_run();
        let p2 = path.clone();
        let pump = std::thread::spawn(move || {
            let c = Connection::open(p2).unwrap();
            c.busy_timeout(Duration::from_secs(5)).unwrap();
            super::pump_once(run, &c, NOW, ON)
        });
        while yantrik_kernel::busy_waits() == waits {
            std::thread::sleep(Duration::from_millis(2)); // the pump is inside the take, waiting
        }
        match reset {
            "restarted" => {
                svc.set(|s| s.status = "restarted");
                assert_eq!(sync_once(), SyncOutcome::Restarted);
            }
            "off" => {
                svc.set(|s| s.enabled = false);
                assert_eq!(sync_once(), SyncOutcome::Off);
            }
            _ => forget(),
        }
        release.send(()).unwrap(); // the reset has returned; now the writer lets go
        writer.join().unwrap();
        let out = pump.join().unwrap();
        assert_eq!((out.stop, out.taken, out.acked), (PumpStop::Reset, 0, 0), "{reset}: {out:?}");
        for table in ["agenda", "signals_taken", "agenda_evidence"] {
            let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{reset}: {table} has a row written after the reset");
        }
        assert_eq!((svc.count(method::ACK), carried(), svc.pending()), (0, 0, 3), "{reset}");
        seam::remove();
    }
}

/// 1 (round 5, the mirror). A commit that got the lock before the reset is whole: the rows and the pump's own
/// count agree, and the reset after it clears what it should and nothing else.
#[test]
fn a_commit_that_got_there_first_is_whole() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let c = mem();
    let r = pump_once(&c, NOW, ON);
    assert_eq!((r.taken, r.acked), (3, 3));
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM signals_taken", [], |r| r.get(0)).unwrap();
    assert_eq!(rows as usize, r.taken);
    forget();
    let rows: i64 = c.query_row("SELECT COUNT(*) FROM signals_taken", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 3, "a reset undoes nothing that was written whole");
    // And the other order: the commit lock is held across the reset's atomics, then the pump's gate finds the run gone.
    let svc2 = Svc::new((10..13).map(mail).collect());
    svc2.install();
    let c2 = mem();
    let run = current_run();
    let guard = COMMIT.lock().unwrap();
    let pump = std::thread::spawn(move || {
        let out = super::pump_once(run, &c2, NOW, ON);
        let rows: i64 = c2.query_row("SELECT COUNT(*) FROM signals_taken", [], |r| r.get(0)).unwrap();
        (out, rows)
    });
    let resetter = std::thread::spawn(forget);
    std::thread::sleep(Duration::from_millis(100));
    drop(guard);
    resetter.join().unwrap();
    let (out, rows) = pump.join().unwrap();
    // The pump either committed whole before the reset passed through the lock, or was refused: never half.
    assert!(
        (out.stop == PumpStop::Reset && out.taken == 0 && rows == 0) || (out.taken == 3 && rows == 3),
        "{out:?} rows {rows}"
    );
    seam::remove();
}

/// 5/6 (round 4, a and b). A pump that began before a reset does nothing after it: `pending` held open across
/// a sync that answers `Restarted` or `Off`, and across `forget()`, then answers three signals: nothing is
/// taken, nothing acknowledged, `pending` is not asked a second time, and the service still holds all three.
#[test]
fn a_pump_in_flight_across_a_reset_takes_and_acknowledges_nothing() {
    let _t = turn();
    for reset in ["restarted", "off", "forget"] {
        let svc = Svc::new((0..3).map(mail).collect());
        let (entered, release) = (Arc::new(AtomicBool::new(false)), Arc::new((Mutex::new(false), std::sync::Condvar::new())));
        let (me, e2, r2, used) = (svc.clone(), entered.clone(), release.clone(), Arc::new(AtomicBool::new(false)));
        seam::install(Arc::new(move |m, p, _| {
            if m == method::PENDING && !used.swap(true, Ordering::SeqCst) {
                e2.store(true, Ordering::SeqCst);
                let (lock, cv) = &*r2;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
            }
            me.answer(m, p)
        }));
        let run = current_run();
        let pump = std::thread::spawn(move || {
            let c = mem();
            let out = super::pump_once(run, &c, NOW, ON);
            (out, agenda(&c))
        });
        while !entered.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        match reset {
            "restarted" => {
                svc.set(|s| s.status = "restarted");
                assert_eq!(sync_once(), SyncOutcome::Restarted);
            }
            "off" => {
                svc.set(|s| s.enabled = false);
                assert_eq!(sync_once(), SyncOutcome::Off);
            }
            _ => forget(),
        }
        {
            let (lock, cv) = &*release;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        let (out, in_agenda) = pump.join().unwrap();
        assert_eq!((out.stop, out.taken, out.acked, in_agenda), (PumpStop::Reset, 0, 0, 0), "{reset}");
        assert_eq!(svc.count(method::PENDING), 1, "{reset}: pending was not asked a second time");
        assert_eq!(svc.count(method::ACK), 0, "{reset}");
        assert_eq!((svc.pending(), carried()), (3, 0), "{reset}");
        seam::remove();
    }
}

/// 5/6 (round 4, c). A pump admitted before `forget()` leaves a fresh carry as it was and makes no call.
#[test]
fn a_stale_admission_displaces_no_newer_carry_and_asks_nothing() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let c = mem();
    let old = current_run();
    forget(); // the reset after the old pump was admitted, before it reached the door
    let fresh = current_run();
    svc.set(|s| s.fail.push("email.ack"));
    let r = super::pump_once(fresh, &c, NOW, ON);
    svc.set(|s| {
        s.fail.clear();
        s.calls.clear();
    });
    assert_eq!((r.taken, carried()), (3, 3), "the new run holds three");
    let stale = super::pump_once(old, &c, NOW + 1.0, ON);
    assert_eq!((stale.stop, stale.taken, stale.acked), (PumpStop::Reset, 0, 0));
    assert_eq!(carried(), 3, "the fresh carry is as it was");
    assert!(svc.calls().is_empty(), "and the stale pump asked the service nothing");
    seam::remove();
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

// ---- Off removes what the person never saw (#1863) ----------------------------------------------

fn rows(c: &Connection) -> (i64, i64, i64) {
    let n = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0)).unwrap();
    (n("signals_taken"), n("agenda_evidence"), n("agenda"))
}

/// The namespace the real adapter uses starts with the one the cleanup clears.
#[test]
fn the_mail_namespace_is_the_one_the_adapter_makes() {
    assert!(yantrik_kernel::mail::namespace("any-account").starts_with(MAIL_NAMESPACE));
}

/// 4. A take blocked on the database across Off: after the reset, the cleanup, and the writer's release, no row
/// from that take exists. And the mirror: a take that committed first is seen and removed by the cleanup.
#[test]
fn a_take_blocked_across_off_leaves_no_row_and_one_that_committed_first_is_removed() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let (path, c) = file_db("cleanup-blocked", true);
    let (release, writer) = hold_writer(&path, None);
    let waits = yantrik_kernel::busy_waits();
    let run = current_run();
    let p2 = path.clone();
    let pump = std::thread::spawn(move || {
        let c = Connection::open(p2).unwrap();
        c.busy_timeout(Duration::from_secs(5)).unwrap();
        super::pump_once(run, &c, NOW, ON)
    });
    while yantrik_kernel::busy_waits() == waits {
        std::thread::sleep(Duration::from_millis(2));
    }
    svc.set(|s| s.enabled = false); // the service is confirmed off
    forget(); // the run and the generation end; the commit lock is passed through and released
    // The worker's cleanup does not wait for a writer for ever: with the database held it fails, and removes nothing.
    let held = Connection::open(&path).unwrap();
    held.busy_timeout(Duration::from_millis(50)).unwrap();
    assert!(remove_unseen(&held).is_err());
    release.send(()).unwrap();
    writer.join().unwrap();
    let out = pump.join().unwrap();
    assert_eq!((out.stop, out.taken), (PumpStop::Reset, 0));
    assert_eq!(remove_unseen(&c), Ok(0));
    assert_eq!(rows(&c), (0, 0, 0), "nothing from that take exists");
    seam::remove();
    // The mirror: a take that committed first is whole, and the cleanup removes it, count and rows.
    let svc = Svc::new((10..13).map(mail).collect());
    svc.install();
    let c = mem();
    assert_eq!(pump_once(&c, NOW, ON).taken, 3);
    assert_eq!(rows(&c), (3, 3, 3));
    forget();
    assert_eq!(rows(&c), (3, 3, 3), "forget() alone removes nothing");
    assert_eq!(remove_unseen(&c), Ok(3));
    assert_eq!(rows(&c), (0, 0, 0));
    seam::remove();
}

/// 5/8. The cleanup is asked of the worker and answered on the worker's connection, with the service called
/// not once: rows from before, no `describe`, no `sync`, nothing.
#[test]
fn the_worker_answers_a_cleanup_on_its_own_connection_and_the_service_is_not_called() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let c = mem();
    assert_eq!(pump_once(&c, NOW, ON).taken, 3);
    let before = svc.calls().len();
    // No ask, no cleanup.
    assert!(!serve_cleanup(&c, |_g, run| run()));
    let asker = std::thread::spawn(|| request_cleanup(7, Duration::from_secs(10)));
    let mut served = false;
    while !served {
        served = serve_cleanup(&c, |_g, run| run());
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(asker.join().unwrap(), Ok(3));
    assert_eq!(rows(&c), (0, 0, 0));
    assert_eq!(svc.calls().len(), before, "the service was not called by the cleanup");
    // A worker that never comes: the ask is withdrawn, and a late turn finds nothing to do.
    assert_eq!(request_cleanup(7, Duration::from_millis(60)), Err(()));
    assert!(!serve_cleanup(&c, |_g, run| run()), "a late turn finds nothing to do");
    seam::remove();
}

/// 6. The write is refused (the connection fails): the answer is an error and nothing was removed.
#[test]
fn a_refused_write_removes_nothing_and_says_so() {
    let c = mem();
    let svc_rows: Vec<_> = (0..3).map(|i| yantrik_brain::ingest::Signal {
        namespace: format!("{MAIL_NAMESPACE}acct"),
        identity: format!("id{i}"),
        kind: "mail.new".into(),
        at: NOW as i64,
        group_key: format!("g{i}"),
        labels: yantrik_brain::ingest::Labels::outside(
            "mail",
            yantrik_brain::ingest::Privacy::Private,
            yantrik_brain::ingest::Sender::Stranger,
            yantrik_brain::ingest::Authenticated::Unknown,
            false,
        ),
        needs_review: false,
    }).collect();
    yantrik_brain::ingest::take(&c, NOW, ON, &svc_rows).unwrap();
    c.execute_batch("CREATE TRIGGER refuse BEFORE DELETE ON agenda BEGIN SELECT RAISE(ABORT, 'refused'); END;").unwrap();
    assert_eq!(remove_unseen(&c), Err(()));
    assert_eq!(rows(&c), (3, 3, 3));
    c.execute_batch("DROP TRIGGER refuse").unwrap();
    assert_eq!(remove_unseen(&c), Ok(3));
}

/// 9. A restart, a lock-and-Private pump (the brain switches), and `forget()` remove nothing that was written.
#[test]
fn a_restart_private_mode_and_a_reset_remove_nothing() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let c = mem();
    assert_eq!(pump_once(&c, NOW, ON).taken, 3);
    svc.set(|s| s.status = "restarted");
    assert_eq!(sync_once(), SyncOutcome::Restarted);
    assert_eq!(rows(&c), (3, 3, 3), "Restarted removes nothing");
    let private = Switches { private: true, enabled: true };
    assert_eq!(pump_once(&c, NOW, private).taken, 0);
    forget();
    assert_eq!(rows(&c), (3, 3, 3), "Private mode and a reset remove nothing");
    seam::remove();
}

/// 4. An idle worker answers at once: the waker puts one command on its queue (here, a thread that serves),
/// with no Think tick; the check the shell gives (state, under its lock) can refuse, and then nothing is
/// removed; a repeated request finds nothing.
#[test]
fn an_idle_worker_answers_a_cleanup_at_once_and_a_refused_check_removes_nothing() {
    let _t = turn();
    let svc = Svc::new((0..3).map(mail).collect());
    svc.install();
    let (path, c) = file_db("woken", true);
    drop(c);
    assert_eq!(pump_once(&Connection::open(&path).unwrap(), NOW, ON).taken, 3);
    let refuse = Arc::new(AtomicBool::new(true));
    let (p2, r2) = (path.clone(), refuse.clone());
    set_waker(Box::new(move || {
        let (p, r) = (p2.clone(), r2.clone());
        std::thread::spawn(move || {
            let w = Connection::open(p).unwrap();
            serve_cleanup(&w, |g, run| if r.load(Ordering::SeqCst) || g != 7 { Err(()) } else { run() });
        });
    }));
    let c = Connection::open(&path).unwrap();
    let t = Instant::now();
    assert_eq!(request_cleanup(7, Duration::from_secs(10)), Err(()), "the check refused it");
    assert_eq!(rows(&c), (3, 3, 3), "a refused request deletes nothing");
    refuse.store(false, Ordering::SeqCst);
    assert_eq!(request_cleanup(7, Duration::from_secs(10)), Ok(3));
    assert!(t.elapsed() < Duration::from_secs(5), "no tick was waited for");
    assert_eq!(rows(&c), (0, 0, 0));
    // A repeat: nothing is asked, nothing to serve.
    assert!(!serve_cleanup(&c, |_g, run| run()));
    set_waker(Box::new(|| {}));
    seam::remove();
}

/// 5. The count is made when asked, by the worker, for the live run, and `describe` only reads what was
/// completed: no worker, no answer at the deadline (and no wait beyond it); a read that fails after a good one is
/// absent, not the old number; a run that ends during the read drops the result; an old count is not shown.
#[test]
fn the_unseen_count_is_asked_for_with_a_deadline_and_never_kept_beyond_its_run() {
    let _t = turn();
    let svc = Svc::new((0..4).map(mail).collect());
    svc.install();
    let c = Arc::new(Mutex::new(mem()));
    assert_eq!(pump_once(&c.lock().unwrap(), NOW, ON).taken, 4);
    forget();
    let c2 = c.clone();
    set_waker(Box::new(move || {
        let c = c2.clone();
        std::thread::spawn(move || {
            serve_count(&c.lock().unwrap());
        });
    }));
    assert_eq!(recent_unseen(Duration::from_secs(5)), None, "nothing counted yet: absent, and no call made");
    assert_eq!(count_unseen_now(Duration::from_secs(5)), Some(4));
    assert_eq!(recent_unseen(Duration::from_secs(5)), Some(4));
    assert_eq!(recent_unseen(Duration::ZERO), None, "an old count is not shown");
    // The run ends (a switch change): what was counted is not the live run's.
    forget();
    assert_eq!(recent_unseen(Duration::from_secs(5)), None);
    // A switch change during the read: the result is dropped, not published.
    let c3 = c.clone();
    set_waker(Box::new(move || {
        let c = c3.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            serve_count(&c.lock().unwrap());
        });
    }));
    let reader = std::thread::spawn(|| count_unseen_now(Duration::from_secs(5)));
    std::thread::sleep(Duration::from_millis(30));
    forget();
    assert_eq!(reader.join().unwrap(), None);
    assert_eq!(recent_unseen(Duration::from_secs(5)), None);
    // A good count, then a failed read: absent.
    set_waker(Box::new({
        let c = c.clone();
        move || {
            let c = c.clone();
            std::thread::spawn(move || {
                serve_count(&c.lock().unwrap());
            });
        }
    }));
    c.lock().unwrap().execute_batch("ALTER TABLE agenda RENAME TO agenda_gone").unwrap();
    assert_eq!(count_unseen_now(Duration::from_secs(5)), None);
    assert_eq!(recent_unseen(Duration::from_secs(5)), None);
    c.lock().unwrap().execute_batch("ALTER TABLE agenda_gone RENAME TO agenda").unwrap();
    // A blocked read (the worker never answers): absent at the deadline, and the call returns at it.
    set_waker(Box::new(|| {}));
    let t = Instant::now();
    assert_eq!(count_unseen_now(Duration::from_millis(100)), None);
    assert!(t.elapsed() < Duration::from_millis(600), "{:?}", t.elapsed());
    // A read that has begun is not waited for beyond the deadline either.
    let started = Arc::new(AtomicBool::new(false));
    let s2 = started.clone();
    let c4 = c.clone();
    set_waker(Box::new(move || {
        let (c, s) = (c4.clone(), s2.clone());
        std::thread::spawn(move || {
            serve(&COUNT, |_| {
                s.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(800));
                let _ = &c;
                Some(1)
            });
        });
    }));
    let t = Instant::now();
    assert_eq!(count_unseen_now(Duration::from_millis(100)), None);
    assert!(started.load(Ordering::SeqCst) && t.elapsed() < Duration::from_millis(500), "no shared grace: {:?}", t.elapsed());
    std::thread::sleep(Duration::from_millis(900));
    set_waker(Box::new(|| {}));
    assert_eq!(remove_unseen(&c.lock().unwrap()), Ok(4));
    seam::remove();
}

/// 3. A cleanup request carries the generation of its Off: the worker's check sees the number, and the answer
/// is whatever the check says; a request for another generation can be refused without touching the rows.
#[test]
fn a_cleanup_request_carries_the_generation_of_its_off() {
    let _t = turn();
    let c = Arc::new(Mutex::new(mem()));
    let seen = Arc::new(Mutex::new(Vec::<u64>::new()));
    let (c2, s2) = (c.clone(), seen.clone());
    set_waker(Box::new(move || {
        let (c, s) = (c2.clone(), s2.clone());
        std::thread::spawn(move || {
            serve_cleanup(&c.lock().unwrap(), |g, run| {
                s.lock().unwrap().push(g);
                if g == 2 { run() } else { Err(()) }
            });
        });
    }));
    assert_eq!(request_cleanup(1, Duration::from_secs(5)), Err(()));
    assert_eq!(request_cleanup(2, Duration::from_secs(5)), Ok(0));
    assert_eq!(*seen.lock().unwrap(), [1, 2]);
    set_waker(Box::new(|| {}));
}

/// The judge's read of one mail: the service's answer as the judge's own words, and a failure is only that.
#[test]
fn the_text_of_a_mail_reaches_the_judge_as_it_is_and_every_failure_is_only_a_failure() {
    use crate::mail_judge::Read;
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.install();
    assert!(matches!(text_for_judge("m1"), Read::Text { subject, body, cut: true } if subject.contains(MARK) && body.contains(MARK)));
    assert!(matches!(text_for_judge("gone"), Read::Gone));
    assert!(matches!(text_for_judge("off"), Read::Disabled));
    assert!(matches!(text_for_judge("fail"), Read::Failed), "the service's error text could hold the mail's");
    assert!(matches!(text_for_judge("odd"), Read::Failed), "an answer this build cannot read");
    assert_eq!(svc.count(method::TEXT_FOR_JUDGE), 5);
    seam::remove();
}
