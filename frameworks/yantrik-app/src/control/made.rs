//! After an `app.act` by a helper settles with something made, tell the shell (#1545, receipts).
//!
//! Called from `ControlRpc::handle_from` on the **final** reply of an `app.act`: the immediate answer, or
//! the one an explicit-settle action finishes later (`finish_later_published`), which is when the object and
//! its key exist. Never for `app.press`, so the shell's own take-back press records nothing. When the caller
//! was not the person (an agent token, or the mind account) and the answer names an `object` and a
//! `take_back` with the app's key, the thing is put in a small private queue (`<state>/made-queue.jsonl`,
//! `0600`, bounded) and a worker tells the shell, with backoff, until the shell confirms. The shell's
//! confirmation is idempotent on (app, object), so a retry after a lost answer writes nothing twice. A queue
//! left by a process that stopped, or by a worker that used up its rounds, is delivered when the app starts
//! ([`at_start`]) and by the next act that finds something made; a worker re-checks the queue after it
//! clears its flag, so an entry queued at that instant is not left waiting. Under #1554 a thing counts as
//! made-without-a-card only once its receipt is confirmed.
//!
//! **Every caller on the socket is reported, not only a helper.** The app cannot tell the person's `yos`
//! from the companion (the companion calls from the shell's own process, with no token) or from an attached
//! mind with none, so it sends what it saw of the caller (pid, account, whether a token came, a hash of the
//! act's arguments) and the shell sorts it with `mind_view::classify`; for the person it writes nothing.

use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use yantrik_ipc_transport::made::{self, Made, Who};
use yantrik_surface::Caller;

pub(crate) use yantrik_ipc_transport::made::sha_of_args;

/// The most entries the queue keeps; the oldest go first.
const QUEUE_MAX: usize = 200;
/// The first wait between tries; it doubles to [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(300);
/// How many rounds one worker tries before it leaves the queue for the next act.
const ROUNDS: u32 = 12;

/// One thing made, waiting for the shell to confirm it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    action: String,
    object: Value,
    key: String,
    caller: String,
    who: Who,
    args_sha: String,
    /// The grant the act spent, if it was an asked act.
    grant: String,
    made_by: String,
}

impl Entry {
    fn to_json(&self) -> Value {
        json!({ "action": self.action, "object": self.object, "key": self.key, "caller": self.caller,
            "pid": self.who.pid, "uid": self.who.uid, "token": self.who.token, "mind_account": self.who.mind_account,
            "cgroup": self.who.cgroup, "started": self.who.started,
            "args_sha": self.args_sha, "grant": self.grant, "made_by": self.made_by })
    }
    fn from_json(v: &Value) -> Option<Entry> {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let who = Who { pid: v["pid"].as_u64().and_then(|p| u32::try_from(p).ok()), uid: v["uid"].as_u64().and_then(|p| u32::try_from(p).ok()), token: v["token"].as_bool().unwrap_or(false), mind_account: v["mind_account"].as_bool().unwrap_or(false), cgroup: v["cgroup"].as_str().map(str::to_string), started: v["started"].as_u64() };
        Some(Entry { action: v["action"].as_str()?.into(), object: v["object"].clone(), key: v["key"].as_str()?.into(), caller: text("caller"), who, args_sha: text("args_sha"), grant: text("grant"), made_by: text("made_by") })
    }
    fn same_object(&self, other: &Entry) -> bool {
        self.action == other.action && self.object["id"] == other.object["id"] && self.object["kind"] == other.object["kind"]
    }
}

fn read(file: &Path) -> Vec<Entry> {
    std::fs::read_to_string(file).map(|t| t.lines().filter_map(|l| Entry::from_json(&serde_json::from_str(l).ok()?)).collect()).unwrap_or_default()
}

/// Write `entries` as the whole queue, `0600`, by a temporary file and a rename.
fn write(file: &Path, entries: &[Entry]) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = file.with_extension("jsonl.new");
    let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&temp)?;
    out.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    let dropped = entries.len().saturating_sub(QUEUE_MAX);
    if dropped > 0 {
        tracing::warn!(dropped_count = dropped, "the queue of things made is full; the oldest were dropped and the shell will not be told of them");
    }
    for e in entries.iter().skip(dropped) {
        writeln!(out, "{}", e.to_json())?;
    }
    out.sync_all()?;
    std::fs::rename(&temp, file)
}

/// One lock for the queue file: the worker and a new act both change it.
static QUEUE: Mutex<()> = Mutex::new(());

fn enqueue(file: &Path, entry: Entry) -> std::io::Result<()> {
    let _one = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read(file);
    if all.iter().any(|e| e.same_object(&entry)) {
        return Ok(());
    }
    all.push(entry);
    write(file, &all)
}

/// Take what was told off the queue. A write that fails is tried again: an entry left behind after the
/// shell confirmed it would be told a second time.
fn remove(file: &Path, entry: &Entry) {
    let _one = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let rest: Vec<Entry> = read(file).into_iter().filter(|e| !e.same_object(entry)).collect();
    for _ in 0..3 {
        if write(file, &rest).is_ok() {
            return;
        }
    }
    tracing::warn!("what the shell confirmed could not be taken off the queue; it may be told again");
}

/// Held from the moment an entry is read as still queued until it is off the queue, so that however many
/// workers there are, and whatever snapshot of the queue each took, a thing is told once (#1580).
static DELIVERING: Mutex<()> = Mutex::new(());

/// Tell the shell of everything queued, oldest first, until it has confirmed each or `rounds` are used up,
/// waiting `wait` (doubling) between rounds. What the shell confirms leaves the queue.
/// `true` when the queue was left empty, `false` when `rounds` ran out with entries still waiting.
fn deliver(file: &Path, tell: &dyn Fn(&Made<'_>) -> Result<(), String>, sleep: &dyn Fn(Duration), rounds: u32) -> bool {
    let mut wait = FIRST_WAIT;
    for round in 0..rounds {
        let pending = read(file);
        if pending.is_empty() {
            return true;
        }
        for entry in &pending {
            // A worker's snapshot can be old: another may have told this since. Look again, under the lock.
            let _one = DELIVERING.lock().unwrap_or_else(|e| e.into_inner());
            if !read(file).iter().any(|e| e == entry) {
                continue;
            }
            let told = tell(&Made { action: &entry.action, object: &entry.object, key: &entry.key, caller: &entry.caller, who: entry.who.clone(), args_sha: &entry.args_sha, grant: &entry.grant, made_by: &entry.made_by });
            match told {
                Ok(()) => remove(file, entry),
                Err(why) => tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why), round, "the shell was not told what was made; it will be again"),
            }
        }
        if read(file).is_empty() {
            return true;
        }
        sleep(wait);
        wait = (wait * 2).min(LONGEST_WAIT);
    }
    false
}

/// What the app saw of the caller, as a sentence: whether an agent token came, and the
/// program the kernel names for it. Never a token.
fn caller_line(who: Option<&Caller>, by_agent: bool) -> String {
    let program = who
        .and_then(|c| std::fs::read_link(format!("/proc/{}/exe", c.pid)).ok())
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "a program the kernel would not name".into());
    format!("{} through {program}", if by_agent { "an agent" } else { "a mind" })
}

/// The entry for a final `app.act` reply, when the caller was a helper and the answer names something made.
fn entry_for(who: Option<&Caller>, by_agent: bool, action: &str, facts_of_act: &Facts, reply: &Value) -> Option<Entry> {
    if !made::is_worth_telling(who.is_some(), by_agent) {
        return None;
    }
    let (object, key) = made::made_in(reply)?;
    let facts = Who {
        pid: who.and_then(|c| u32::try_from(c.pid).ok()).filter(|p| *p > 0),
        uid: who.map(|c| c.uid),
        token: by_agent,
        mind_account: who.is_some_and(|c| c.the_mind || yantrik_ipc_transport::mind_door::is_mind(c.uid)),
        cgroup: facts_of_act.seen.0.clone(),
        started: facts_of_act.seen.1,
    };
    // The agent the shell says the call's token belongs to: with it the receipt stands in that agent's own chat, beside the words
    // about it. Asked only for a call that made something; an app that names its maker itself is asked when the shell is silent.
    let made_by = facts_of_act.token.as_deref().and_then(yantrik_ipc_transport::reach::identity_of).unwrap_or_else(|| made::made_by_in(reply));
    Some(Entry { action: action.to_string(), object, key, caller: caller_line(who, by_agent), who: facts, args_sha: facts_of_act.sha.clone(), grant: facts_of_act.grant.clone(), made_by })
}

static WORKING: AtomicBool = AtomicBool::new(false);

/// For the tests: the queue of `app_id` is empty and no worker is running, so everything made has been told.
#[cfg(test)]
pub(crate) fn is_quiet(app_id: &str) -> bool {
    !WORKING.load(Ordering::SeqCst) && read(&queue_file(app_id)).is_empty()
}

/// How the shell is told: the real call, or a test's stand-in.
type Tell = dyn Fn(&Made<'_>) -> Result<(), String> + Send + Sync;
static TELL: Mutex<Option<std::sync::Arc<Tell>>> = Mutex::new(None);

/// Install how the shell is told, for the tests of this crate; `None` for the real call.
#[cfg(test)]
pub(crate) fn tell_with(f: Option<std::sync::Arc<Tell>>) {
    *TELL.lock().unwrap_or_else(|e| e.into_inner()) = f;
}

fn tell_now(m: &Made<'_>) -> Result<(), String> {
    let stand_in = TELL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match stand_in {
        Some(f) => f(m),
        None => made::tell_the_shell(m),
    }
}

/// Where the queue is kept: the app's own state folder.
fn queue_file(app_id: &str) -> PathBuf {
    // Under test, a folder of the run's own, never the person's state folder.
    #[cfg(test)]
    return std::env::temp_dir().join(format!("yantrik-made-queue-test-{}/{app_id}.jsonl", std::process::id()));
    #[cfg(not(test))]
    crate::paths::Paths::for_app(app_id).state_dir().join("made-queue.jsonl")
}

/// The final reply to an `app.act` (`action`): queue and tell the shell what it says was made, if the caller was
/// a helper. Off the caller's thread; the act is done and never waits on this.
pub(crate) fn after_act(app_id: &str, who: Option<Caller>, by_agent: bool, action: &str, facts: Facts, reply: &Value) {
    let file = queue_file(app_id);
    after_act_in(file, who, by_agent, action, &facts, reply, deliver_in_background);
}

/// What the app saw of one `app.act` call at its start, kept to report what the act made: a hash of its
/// arguments, the grant it carried, and the caller's process facts.
#[derive(Default)]
pub(crate) struct Facts {
    pub sha: String,
    pub grant: String,
    pub seen: Seen,
    /// The call's agent token, to ask the shell whose it is. In memory for this one call; never queued, told or logged.
    pub token: Option<String>,
}

/// The facts of the call `params`, read at its start, while the caller's connection is open.
pub(crate) fn act_facts(params: &Value, who: Option<&Caller>) -> Facts {
    Facts { sha: made::sha_of_args(params.get("args")), grant: params["grant"].as_str().unwrap_or_default().to_string(), seen: seen(who), token: params["agent_token"].as_str().filter(|t| !t.is_empty()).map(str::to_string) }
}

/// What the app saw of the caller's process, read at the start of the call: its cgroup text and start time.
pub(crate) type Seen = (Option<String>, Option<u64>);

/// Read the caller's cgroup and start time now, while its connection is open (`handle_from`, before the act runs).
pub(crate) fn seen(who: Option<&Caller>) -> Seen {
    who.and_then(|c| u32::try_from(c.pid).ok()).filter(|p| *p > 0).map_or((None, None), made::capture)
}

/// The app has started: tell the shell of what a worker that used up its rounds, or a process that
/// stopped, left queued. Nothing queued, nothing started.
pub(crate) fn at_start(app_id: &str) {
    let file = queue_file(app_id);
    if !read(&file).is_empty() {
        deliver_in_background(file);
    }
}

fn after_act_in(file: PathBuf, who: Option<Caller>, by_agent: bool, action: &str, facts: &Facts, reply: &Value, start: fn(PathBuf)) {
    let Some(entry) = entry_for(who.as_ref(), by_agent, action, facts, reply) else { return };
    if let Err(e) = enqueue(&file, entry) {
        tracing::warn!(kind = ?e.kind(), "could not keep what was made to tell the shell");
        return;
    }
    start(file);
}

fn deliver_in_background(file: PathBuf) {
    if WORKING.swap(true, Ordering::SeqCst) {
        return; // the worker running reads the queue again each round
    }
    let spawned = std::thread::Builder::new().name("yos-made".into()).spawn(move || {
        loop {
            let emptied = deliver(&file, &tell_now, &std::thread::sleep, ROUNDS);
            WORKING.store(false, Ordering::SeqCst);
            // An entry queued after the last empty check saw a worker running and started none: look again,
            // and take the flag back only if there is something and nobody else has. A worker that used up
            // its rounds does not go round again; the next start or act delivers.
            if !emptied || read(&file).is_empty() || WORKING.swap(true, Ordering::SeqCst) {
                return;
            }
        }
    });
    if spawned.is_err() {
        WORKING.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-made-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("made-queue.jsonl")
    }

    fn facts(sha: &str, cgroup: Option<&str>) -> Facts {
        Facts { sha: sha.into(), grant: String::new(), seen: (cgroup.map(str::to_string), cgroup.map(|_| 5)), token: None }
    }

    fn entry(id: &str) -> Entry {
        Entry { action: "add_event".into(), object: json!({ "kind": "event", "id": id, "label": "x" }), key: "ab12".into(), caller: "an agent through yos-mcp".into(), who: Who { pid: Some(7), uid: Some(1000), token: true, mind_account: false, cgroup: Some("0::/x\n".into()), started: Some(9) }, args_sha: "ff".into(), grant: String::new(), made_by: "agent mind:7".into() }
    }

    fn reply(id: &str) -> Value {
        json!({ "result": { "object": { "kind": "event", "id": id, "label": "x" }, "take_back": { "action": "take_back_event", "args": { "id": id, "key": "ab12" } } } })
    }

    #[test]
    fn a_line_names_the_kind_of_caller_and_never_a_token() {
        assert!(caller_line(None, true).starts_with("an agent through "));
        assert!(caller_line(None, false).starts_with("a mind through "));
    }

    #[test]
    fn only_a_helpers_call_with_a_made_thing_makes_an_entry() {
        assert!(entry_for(None, true, "add_event", &facts("ff", None), &reply("ev-1")).is_some(), "an agent token");
        assert!(entry_for(None, false, "add_event", &facts("ff", None), &reply("ev-1")).is_none(), "the person's own call");
        assert!(entry_for(None, true, "add_event", &facts("ff", None), &json!({ "result": { "added": "x" } })).is_none(), "nothing made");
        assert!(entry_for(None, true, "add_event", &facts("ff", None), &json!(null)).is_none(), "an act that has not answered yet");
    }

    #[test]
    fn a_plain_caller_with_no_token_is_reported_for_the_shell_to_sort() {
        let caller = Caller { pid: 4242, uid: 1000, gid: 1000, the_mind: false };
        let e = entry_for(Some(&caller), false, "add_event", &facts("ab", Some("0::/user.slice/x\n")), &json!({ "result": { "object": { "kind": "event", "id": "ev-1", "label": "x" }, "take_back": { "args": { "key": "k" } }, "made_by": "yantrik-ui" } })).expect("the companion calls with no token");
        assert_eq!((e.who.pid, e.who.uid, e.who.token, e.who.mind_account), (Some(4242), Some(1000), false, false));
        assert_eq!((e.args_sha.as_str(), e.made_by.as_str()), ("ab", "yantrik-ui"));
        let back = Entry::from_json(&e.to_json()).unwrap();
        assert_eq!((back.who, back.args_sha, back.made_by), (e.who, e.args_sha, e.made_by), "the queue file keeps the facts");
        let mind = Caller { the_mind: true, ..caller };
        assert!(entry_for(Some(&mind), false, "add_event", &facts("ab", None), &reply("ev-1")).unwrap().who.mind_account);
    }

    #[test]
    fn an_entry_left_by_a_worker_that_gave_up_is_delivered_when_the_app_starts() {
        let f = file("start");
        enqueue(&f, entry("ev-1")).unwrap();
        let gave_up = deliver(&f, &|_| Err("down".into()), &|_| {}, 3);
        assert!(!gave_up && read(&f).len() == 1, "the worker stopped with it still queued");
        let told = RefCell::new(0);
        assert!(deliver(&f, &|_| { *told.borrow_mut() += 1; Ok(()) }, &|_| {}, 3), "the next delivery empties it");
        assert_eq!((*told.borrow(), read(&f).len()), (1, 0));
    }

    #[test]
    fn the_oldest_entry_dropped_from_a_full_queue_is_said_so() {
        let f = file("dropped");
        let all: Vec<Entry> = (0..QUEUE_MAX + 2).map(|n| entry(&format!("ev-{n}"))).collect();
        write(&f, &all).unwrap();
        assert_eq!(read(&f).len(), QUEUE_MAX);
        let src = include_str!("made.rs").split("#[cfg(test)]").next().unwrap();
        assert!(src.contains("tracing::warn!(dropped"), "a drop is logged, not silent");
    }

    #[test]
    fn the_shell_is_unreachable_the_first_time_and_exactly_one_receipt_is_asked_for() {
        let f = file("retry");
        enqueue(&f, entry("ev-1")).unwrap();
        enqueue(&f, entry("ev-1")).unwrap();
        assert_eq!(read(&f).len(), 1, "the same object is one entry");
        let calls = RefCell::new(Vec::new());
        let tell = |m: &Made<'_>| {
            calls.borrow_mut().push(m.object["id"].as_str().unwrap().to_string());
            if calls.borrow().len() == 1 { Err("the shell did not answer".into()) } else { Ok(()) }
        };
        let waits = RefCell::new(Vec::new());
        deliver(&f, &tell, &|d| waits.borrow_mut().push(d), 5);
        assert_eq!(*calls.borrow(), ["ev-1", "ev-1"], "one failed try, one confirmed");
        assert_eq!(*waits.borrow(), [FIRST_WAIT], "it waited once, between the tries");
        assert!(read(&f).is_empty(), "confirmed, so it leaves the queue");
    }

    #[test]
    fn a_shell_that_never_answers_leaves_it_queued_and_the_waits_grow_to_a_limit() {
        let f = file("never");
        enqueue(&f, entry("ev-1")).unwrap();
        let waits = RefCell::new(Vec::new());
        deliver(&f, &|_| Err("down".into()), &|d| waits.borrow_mut().push(d), 12);
        assert_eq!(read(&f).len(), 1, "still waiting for the next act to try again");
        let waits = waits.into_inner();
        assert_eq!(waits[..3], [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)]);
        assert!(waits.iter().all(|w| *w <= LONGEST_WAIT) && waits.last() == Some(&LONGEST_WAIT));
    }

    #[test]
    fn the_queue_is_private_bounded_and_never_written_through_a_link() {
        let f = file("private");
        for n in 0..(QUEUE_MAX + 5) {
            enqueue(&f, entry(&format!("ev-{n}"))).unwrap();
        }
        let all = read(&f);
        assert_eq!(all.len(), QUEUE_MAX);
        assert_eq!(all[0].object["id"], "ev-5", "the oldest went first");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        let temp = f.with_extension("jsonl.new");
        std::os::unix::fs::symlink(f.with_file_name("elsewhere"), &temp).unwrap();
        assert!(enqueue(&f, entry("ev-x")).is_err(), "a link where the temporary file goes is refused");
        assert!(!f.with_file_name("elsewhere").exists());
    }

    #[test]
    fn workers_that_overlap_tell_a_thing_once() {
        use std::sync::atomic::AtomicUsize;
        let f = file("overlap");
        enqueue(&f, entry("ev-1")).unwrap();
        let told = AtomicUsize::new(0);
        let tell = |_: &Made<'_>| {
            told.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(50)); // the shell takes its time; the others read the queue meanwhile
            Ok(())
        };
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    barrier.wait();
                    assert!(deliver(&f, &tell, &|_| {}, 3));
                });
            }
        });
        assert_eq!(told.load(Ordering::SeqCst), 1, "four workers on one entry, one telling");
        assert!(read(&f).is_empty());
    }

    #[test]
    fn a_helpers_act_is_queued_once_and_the_persons_is_not() {
        fn start(_: PathBuf) {}
        let f = file("after");
        after_act_in(f.clone(), None, false, "add_event", &facts("ff", None), &reply("ev-1"), start);
        assert!(read(&f).is_empty());
        after_act_in(f.clone(), None, true, "add_event", &facts("ff", None), &reply("ev-1"), start);
        after_act_in(f.clone(), None, true, "add_event", &facts("ff", None), &reply("ev-1"), start);
        assert_eq!(read(&f).len(), 1);
    }
}
