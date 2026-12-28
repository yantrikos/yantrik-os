//! The vault answers while the companion is mid-turn, and every lane sees one lock state.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use yantrikdb_core::vault;

use super::*;
use crate::vault_unlock::{Op as VaultOp, Outcome, TEST_SERIAL};

/// Not a real key: a fixed string the tests can look for.
const FAKE_KEY: &str = "gsk_FAKE0000000000000000000000000000000000000000000000";
const FAKE_PASSPHRASE: &str = "fake passphrase for a test";
pub(super) const PROMPT: Duration = Duration::from_secs(5);

pub(super) fn serial() -> std::sync::MutexGuard<'static, ()> {
    TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A real memory-store file in WAL mode with the vault's tables, as the worker makes it.
pub(super) struct Store {
    path: PathBuf,
}

impl Store {
    pub(super) fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("yantrik-lane-{}-{nanos}-{tag}.db", std::process::id()));
        let conn = Connection::open(&path).expect("open the store");
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000;").expect("pragmas");
        vault::init_tables(&conn);
        Store { path }
    }

    /// The companion worker's own connection to the store.
    pub(super) fn connect(&self) -> Connection {
        let conn = Connection::open(&self.path).expect("open the store");
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn
    }

    pub(super) fn path(&self) -> &str {
        self.path.to_str().unwrap()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        remove_db(&self.path);
    }
}

fn remove_db(path: &std::path::Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}

fn put(lane: &VaultLane, id: &str, value: &str) -> Reply {
    lane.keys(Op::Store { id: id.into(), value: value.into() }, PROMPT).expect("the lane answers")
}

fn read(lane: &VaultLane, id: &str) -> Reply {
    lane.keys(Op::Value { id: id.into() }, PROMPT).expect("the lane answers")
}

/// The lane answers while another connection sits in a transaction, as a turn's does. (In WAL
/// mode a reader never blocks anyone; the 520 bug was the worker's command loop, which
/// `a_vault_call_returns_while_the_worker_is_mid_turn` pins through the bridge.)
#[test]
fn the_lane_answers_beside_a_connection_in_a_transaction() {
    let _g = serial();
    vault::lock();
    let store = Store::new("turn");
    let lane = VaultLane::start(store.path());
    assert_eq!(put(&lane, "groq", FAKE_KEY), Reply::Done);

    let turn_running = Arc::new(AtomicBool::new(true));
    let worker = {
        let (conn, running) = (store.connect(), turn_running.clone());
        std::thread::spawn(move || {
            conn.execute_batch("BEGIN; SELECT count(*) FROM vault_entries;").unwrap();
            std::thread::sleep(Duration::from_secs(3));
            conn.execute_batch("COMMIT").unwrap();
            running.store(false, Ordering::SeqCst);
        })
    };
    std::thread::sleep(Duration::from_millis(100));

    let started = Instant::now();
    let one = Duration::from_secs(1);
    let value = lane.keys(Op::Value { id: "groq".into() }, one).expect("answered inside a second");
    let tails = lane.keys(Op::Tails, one).expect("answered inside a second");
    let state = lane.vault(VaultOp::Read, one).expect("answered inside a second");
    let stored = lane.keys(Op::Store { id: "cloudflare".into(), value: "b".into() }, one).expect("a write too");

    assert!(turn_running.load(Ordering::SeqCst), "the turn was still running when the vault answered");
    assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());
    assert!(value == Reply::Value(Some(FAKE_KEY.into())));
    assert!(matches!(&tails, Reply::Tails(t) if t.get("groq").map(String::as_str) == Some("0000")));
    assert!(!state.status.protected);
    assert_eq!(stored, Reply::Done);
    worker.join().unwrap();
}

/// Readers on every road at once (the door, the gateway, the free tiers) are all answered.
#[test]
fn readers_on_every_road_are_answered_together() {
    let _g = serial();
    vault::lock();
    let store = Store::new("many");
    let lane = Arc::new(VaultLane::start(store.path()));
    assert_eq!(put(&lane, "groq", FAKE_KEY), Reply::Done);
    let readers: Vec<_> = (0..8)
        .map(|_| {
            let lane = lane.clone();
            std::thread::spawn(move || {
                lane.keys(Op::Value { id: "groq".into() }, Duration::from_secs(2)).map(|r| r == Reply::Value(Some(FAKE_KEY.into())))
            })
        })
        .collect();
    for r in readers {
        assert_eq!(r.join().unwrap(), Ok(true));
    }
}

/// One unlock state: locking is the engine's process-wide call, and the very next operation on
/// the lane, and on any other connection, sees it. Opening is seen by both as well.
#[test]
fn lock_and_unlock_are_seen_the_same_by_every_lane() {
    use yantrik_companion::tools::provider_keys as companion;
    let _g = serial();
    vault::lock();
    let store = Store::new("lock");
    let lane = VaultLane::start(store.path());

    let protected = lane.vault(VaultOp::Adopt(FAKE_PASSPHRASE.into()), PROMPT).expect("answered");
    assert!(matches!(protected.outcome, Some(Outcome::Protected)));
    assert_eq!(put(&lane, "groq", FAKE_KEY), Reply::Done);
    // The worker's own connection (as its vault tools use) agrees that it is open.
    let worker = store.connect();
    assert!(vault::is_protected(&worker) && vault::is_unlocked());
    assert!(companion::load_all(&worker).is_ok());

    let locked = vault_unlock::screen_lock_for_test();
    assert_eq!(read(&lane, "groq"), Reply::Locked, "the lane sees the lock on its next call");
    assert_eq!(put(&lane, "x", "y"), Reply::Locked);
    assert!(companion::load_all(&worker).is_err(), "so does the worker's connection");
    assert!(!lane.vault(VaultOp::Read, PROMPT).unwrap().status.unlocked);

    // The screen is unlocked first, as `unlocked` in `wire::callbacks` does before it offers the
    // password to the vault; a vault is not opened behind a lock.
    drop(locked);
    let opened = lane.vault(VaultOp::Open(FAKE_PASSPHRASE.into()), PROMPT).expect("answered");
    assert!(matches!(opened.outcome, Some(Outcome::Unlocked)));
    assert_eq!(read(&lane, "groq"), Reply::Value(Some(FAKE_KEY.into())));
    assert!(companion::load_all(&worker).is_ok(), "the worker sees it open");

    let wrong = lane.vault(VaultOp::Open("not the passphrase".into()), PROMPT).expect("answered");
    assert!(!matches!(wrong.outcome, Some(Outcome::Unlocked | Outcome::Protected)));
    vault::lock();
}

/// A key written on the lane is on the file for the worker's connection, and the reverse.
#[test]
fn the_lane_and_the_worker_share_one_store() {
    use yantrik_companion::tools::provider_keys as companion;
    let _g = serial();
    vault::lock();
    let store = Store::new("shared");
    let lane = VaultLane::start(store.path());
    assert_eq!(put(&lane, "groq", FAKE_KEY), Reply::Done);
    let worker = store.connect();
    let seen = companion::load_all(&worker).expect("readable");
    assert_eq!(seen.get("groq").map(String::as_str), Some(FAKE_KEY));
    companion::store(&worker, "gemini", FAKE_KEY).expect("stored by the worker");
    assert_eq!(read(&lane, "gemini"), Reply::Value(Some(FAKE_KEY.into())));
    assert_eq!(lane.keys(Op::Remove { id: "groq".into() }, PROMPT).unwrap(), Reply::Done);
    assert!(!companion::load_all(&worker).unwrap().contains_key("groq"));
}

/// Review of #1032, Low 4: a request made before the store exists waits for it (up to its own
/// deadline) instead of being refused, and a store that never comes is a prompt failure.
#[test]
fn a_request_before_the_store_exists_waits_for_it() {
    let _g = serial();
    vault::lock();
    let store = Store::new("late-src");
    let late = std::env::temp_dir().join(format!("yantrik-lane-late-{}.db", std::process::id()));
    remove_db(&late);
    let lane = Arc::new(VaultLane::start(late.to_str().unwrap()));

    let asked = {
        let lane = lane.clone();
        std::thread::spawn(move || lane.vault(VaultOp::Adopt(FAKE_PASSPHRASE.into()), Duration::from_secs(4)))
    };
    std::thread::sleep(Duration::from_millis(600));
    assert!(!late.exists(), "the lane never creates the store");
    std::fs::copy(&store.path, &late).unwrap();
    let reply = asked.join().unwrap().expect("answered once the store appeared");
    assert!(matches!(reply.outcome, Some(Outcome::Protected)));

    let never = std::env::temp_dir().join(format!("yantrik-lane-never-{}.db", std::process::id()));
    let nobody = VaultLane::start(never.to_str().unwrap());
    let started = Instant::now();
    assert_eq!(nobody.keys(Op::Tails, Duration::from_millis(600)).unwrap(), Reply::Failed);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!never.exists());
    vault::lock();
    remove_db(&late);
}

/// The 520 bug, through the bridge's own routing: a stub worker takes a turn (it blocks for 3 s on
/// a command and serves nothing meanwhile, as the real one does inside a model call), and a vault
/// call made during it must return. Routed through the worker's queue, as before #1032, it waits
/// for the turn and fails.
#[test]
fn a_vault_call_returns_while_the_worker_is_mid_turn() {
    let _g = serial();
    vault::lock();
    let store = Store::new("bridge");
    let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded::<crate::bridge::CompanionCommand>();
    let in_turn = Arc::new(AtomicBool::new(false));
    let worker = {
        let in_turn = in_turn.clone();
        std::thread::spawn(move || {
            while let Ok(_command) = cmd_rx.recv() {
                in_turn.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_secs(3));
                in_turn.store(false, Ordering::SeqCst);
            }
        })
    };
    let bridge = crate::bridge::CompanionBridge::with_stub_worker(cmd_tx, store.path());
    let started = Instant::now();
    assert!(bridge.provider_keys(Op::Store { id: "groq".into(), value: FAKE_KEY.into() }, Duration::from_secs(1)).is_ok());
    bridge.queue_turn_for_test();
    std::thread::sleep(Duration::from_millis(200));
    assert!(in_turn.load(Ordering::SeqCst), "the worker is in its turn");

    let one = Duration::from_secs(1);
    let value = bridge.provider_keys(Op::Value { id: "groq".into() }, one).expect("answered inside a second");
    let state = bridge.vault(VaultOp::Read, one).expect("answered inside a second");
    assert!(value == Reply::Value(Some(FAKE_KEY.into())));
    assert!(!state.status.protected);
    assert!(in_turn.load(Ordering::SeqCst), "the turn was still running when the vault answered");
    assert!(started.elapsed() < Duration::from_secs(2), "took {:?}", started.elapsed());
    drop(bridge);
    worker.join().unwrap();
}

fn has_clear_key(conn: &Connection) -> bool {
    conn.query_row("SELECT count(*) FROM vault_security WHERE key = 'vault_dek'", [], |r| r.get::<_, i64>(0)).unwrap() > 0
}

/// Review of #1032, repro 2: protecting the vault while the worker stores a key for the first
/// time. Nothing is lost, every row still opens, and the file holds no clear key beside the wrap.
#[test]
fn protecting_the_vault_while_the_worker_stores_loses_nothing() {
    use yantrik_companion::tools::provider_keys as companion;
    let _g = serial();
    for round in 0..5 {
        vault::lock();
        let store = Store::new(&format!("adopt{round}"));
        let lane = VaultLane::start(store.path());
        let worker_conn = store.connect();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let storing = {
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                std::thread::sleep(Duration::from_millis(30));
                companion::store(&worker_conn, "gemini", FAKE_KEY)
            })
        };
        barrier.wait();
        let adopted = lane.vault(VaultOp::Adopt(FAKE_PASSPHRASE.into()), PROMPT).expect("answered");
        assert!(matches!(adopted.outcome, Some(Outcome::Protected)), "round {round}");
        let stored = storing.join().unwrap();
        let reader = store.connect();
        let all = companion::load_all(&reader).expect("every row still opens");
        if stored.is_ok() {
            assert_eq!(all.get("gemini").map(String::as_str), Some(FAKE_KEY), "round {round}");
        }
        assert!(!has_clear_key(&reader), "round {round}: no clear key beside the wrapping");
    }
    vault::lock();
}

/// Review of #1032, Low 3: a panic in the lane drops that request and the lane comes back.
#[test]
fn a_lane_that_panicked_starts_again() {
    let _g = serial();
    vault::lock();
    let store = Store::new("panic");
    let lane = VaultLane::start(store.path());
    assert_eq!(put(&lane, "groq", FAKE_KEY), Reply::Done);
    lane.poison_for_test();
    let answered = (0..30).find_map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        lane.keys(Op::Value { id: "groq".into() }, Duration::from_secs(1)).ok()
    });
    assert!(answered == Some(Reply::Value(Some(FAKE_KEY.into()))), "the lane did not come back");
}

#[test]
fn a_value_read_back_never_reaches_a_debug_line() {
    let reply = Reply::Value(Some(FAKE_KEY.into()));
    assert!(!format!("{reply:?}").contains(FAKE_KEY));
}

/// The worker has no vault command, so there is no road on which a vault call queues behind a
/// turn; the bridge's two vault methods go to the lane, and only the lane runs the operations.
#[test]
fn the_worker_has_no_vault_command() {
    let source = include_str!("../bridge.rs");
    let code = source.split("#[cfg(test)]").next().unwrap_or(source);
    for banned in ["CompanionCommand::Vault", "CompanionCommand::ProviderKeys", "vault_unlock::run(", "store::run("] {
        assert!(!code.contains(banned), "the worker handles `{banned}` again");
    }
    assert!(code.contains("self.vault_lane.keys(op, timeout)") && code.contains("self.vault_lane.vault(op, timeout)"));

    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, hits);
                continue;
            }
            let name = path.to_string_lossy().replace('\\', "/");
            if !name.ends_with(".rs") || name.ends_with("/vault_lane.rs") || name.contains("/tests") || name.contains("/bin/") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or(&text);
            if code.contains("vault_unlock::run(") || code.contains("store::run(") {
                hits.push(name);
            }
        }
    }
    let mut hits = Vec::new();
    walk(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    assert!(hits.is_empty(), "vault operations run outside the lane in {hits:?}");
}

/// A protected, shut vault in a store, and the lane's own connection to it.
fn shut_vault(tag: &str) -> (Store, Connection) {
    vault::lock();
    let store = Store::new(tag);
    let conn = store.connect();
    assert!(matches!(vault_unlock::run(&conn, VaultOp::Adopt(FAKE_PASSPHRASE.into())).outcome, Some(Outcome::Protected)));
    vault::lock();
    (store, conn)
}

/// A request that reaches the lane while the screen is locked is not opened: the shell's own
/// prompt and the unlock path both come after the screen is up.
#[test]
fn the_vault_does_not_open_behind_a_locked_screen() {
    let _g = serial();
    let (store, _conn) = shut_vault("behind");
    let lane = VaultLane::start(store.path());

    let locked = vault_unlock::screen_lock_for_test();
    for op in [VaultOp::Open(FAKE_PASSPHRASE.into()), VaultOp::Adopt(FAKE_PASSPHRASE.into())] {
        let reply = lane.vault(op, PROMPT).expect("answered");
        assert!(matches!(reply.outcome, Some(Outcome::Unusable(_))), "refused, not opened or wrong");
        assert!(!vault::is_unlocked() && !reply.status.unlocked, "the vault stays shut");
    }
    // Reading the state is not opening.
    assert!(lane.vault(VaultOp::Read, PROMPT).expect("answered").outcome.is_none());

    drop(locked);
    let opened = lane.vault(VaultOp::Open(FAKE_PASSPHRASE.into()), PROMPT).expect("answered");
    assert!(matches!(opened.outcome, Some(Outcome::Unlocked)), "after the unlock it opens");
    vault::lock();
}

/// A sleep during which the shell could not run: the guard locked in its place, and the person unlocked in the guard's own client.
/// No unlock of the shell's follows, and the vault's card answered "the screen is locked" on an open desktop.
#[test]
fn a_lock_the_sleep_guard_made_ends_with_its_own_unlock() {
    let _g = serial();
    let (store, _conn) = shut_vault("guard");
    let lane = VaultLane::start(store.path());
    let open = || lane.vault(VaultOp::Adopt(FAKE_PASSPHRASE.into()), PROMPT).expect("answered").outcome;
    assert!(matches!(open(), Some(Outcome::Unlocked)));

    vault_unlock::on_guards_lock(true);
    assert!(!vault::is_unlocked(), "the key is forgotten as at any lock");
    assert!(matches!(open(), Some(Outcome::Unusable(_))), "its client still holds the screen");

    vault_unlock::on_guards_lock(false);
    assert!(!vault::is_unlocked());
    assert!(matches!(open(), Some(Outcome::Unlocked)), "the person is in: their password opens it");

    // Our own lock is not undone by a note that says the guard's was.
    let locked = vault_unlock::screen_lock_for_test();
    vault_unlock::on_guards_lock(false);
    assert!(matches!(open(), Some(Outcome::Unusable(_))), "locked by the shell itself");
    drop(locked);
    vault::lock();
}

/// The screen locks while the key is being derived, and may be unlocked and locked again before
/// anyone looks: whatever the flag said when the request came, it is looked at again once the vault
/// is open, and a lock in between ends with a shut vault and an answer that says so.
#[test]
fn a_lock_between_the_request_and_the_opening_leaves_the_vault_shut() {
    let _g = serial();
    let (store, conn) = shut_vault("between");

    // Not locked at the start, locked when it has opened.
    let looks = std::cell::Cell::new(0);
    let reply = run_vault_while(&conn, VaultOp::Open(FAKE_PASSPHRASE.into()), &|| {
        looks.set(looks.get() + 1);
        looks.get() > 1
    });
    assert_eq!(looks.get(), 2, "once before it opens and once after");
    assert!(matches!(reply.outcome, Some(Outcome::Unusable(_))), "the caller is not told it opened");
    assert!(!vault::is_unlocked() && !reply.status.unlocked);

    // Never locked: the same call opens, so the test above is about the lock.
    let reply = run_vault_while(&conn, VaultOp::Open(FAKE_PASSPHRASE.into()), &|| false);
    assert!(matches!(reply.outcome, Some(Outcome::Unlocked)) && vault::is_unlocked());
    vault::lock();

    // A wrong passphrase behind a lock that came meanwhile is still just shut.
    let looks = std::cell::Cell::new(0);
    let reply = run_vault_while(&conn, VaultOp::Open("not the passphrase".into()), &|| {
        looks.set(looks.get() + 1);
        looks.get() > 1
    });
    assert!(!reply.outcome.as_ref().is_some_and(Outcome::opened) && !vault::is_unlocked());
    drop(store);
}
