//! The ten tests of slice I1a, against a fake IMAP source: no network.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use yantrik_ipc_contracts::email::method;
use yantrik_service_sdk::ServiceError;

use super::db::Db;
use super::source::{parse_headers, Connector, Header, MailSource, Selected};
use super::sync::{sync_account, AccountView};
use super::MailAdapter;
use crate::accounts::Account;

const T: i64 = 1_800_000_000;
/// The server id the hostinger profile accepts, as the real provider writes it.
const SERVER: &str = "fr-int-smtpin23.hostinger.io";

#[derive(Default, Clone)]
struct Box_ {
    uv: u32,
    msgs: Vec<Header>,
}

#[derive(Default, Clone)]
struct World {
    boxes: HashMap<String, Box_>,
    fail: bool,
    /// The server refuses the search for lower UIDs.
    fail_search: bool,
    /// These UIDs vanish right after the next search for lower UIDs.
    vanish_after_search: Vec<u32>,
    /// Records for these UIDs come back without a header block.
    incomplete: Vec<u32>,
    /// Records the server sends for UIDs that were not asked for.
    volunteer: Vec<u32>,
    /// Whole messages, by UID.
    raw: HashMap<u32, Vec<u8>>,
    /// Run once, after the last read of a sync (a switch-off in flight).
    after_read: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl World {
    fn put(&mut self, mailbox: &str, h: Header) {
        self.boxes.entry(mailbox.into()).or_insert(Box_ { uv: 1, msgs: vec![] }).msgs.push(h);
    }
}

type Shared = Arc<Mutex<World>>;

struct Fake {
    world: Shared,
    selected: String,
    uid_next: u32,
    /// Headers fetched, counted as the server hands them out.
    fetched: Arc<std::sync::atomic::AtomicUsize>,
}

impl Fake {
    fn new(world: &Shared) -> Fake {
        Fake { world: world.clone(), selected: String::new(), uid_next: 0, fetched: Default::default() }
    }
    fn hook(&self) {
        let hook = self.world.lock().unwrap().after_read.clone();
        if let Some(h) = hook {
            h();
        }
    }
}

impl MailSource for Fake {
    fn select(&mut self, mailbox: &str) -> Result<Selected, String> {
        let w = self.world.lock().unwrap();
        if w.fail {
            return Err("server down".into());
        }
        self.selected = mailbox.into();
        let b = w.boxes.get(mailbox).cloned().unwrap_or(Box_ { uv: 1, msgs: vec![] });
        self.uid_next = b.msgs.iter().map(|m| m.uid).max().unwrap_or(0) + 1;
        Ok(Selected { uidvalidity: b.uv, uid_next: self.uid_next })
    }
    // Every read goes through the production paging functions, over this world as the reader.
    fn uid_range(&mut self, first: u32, last: u32) -> Result<Vec<Header>, String> {
        let out = super::paging::page_between(self, first, last);
        self.hook();
        out
    }
    fn newest(&mut self, count: u32) -> Result<Vec<Header>, String> {
        let uid_next = self.uid_next;
        let out = super::paging::page_below(self, uid_next, count);
        self.hook();
        out
    }
    fn before(&mut self, uid: u32, count: u32) -> Result<Vec<Header>, String> {
        super::paging::page_below(self, uid, count)
    }
    fn sent_mailbox(&mut self) -> Result<Option<String>, String> {
        Ok(Some("Sent".into()))
    }
    fn raw(&mut self, uid: u32, most: u32) -> Result<Option<Vec<u8>>, String> {
        let raw = self.world.lock().unwrap().raw.get(&uid).map(|r| r[..r.len().min(most as usize)].to_vec());
        self.hook();
        Ok(raw)
    }
}

impl super::paging::Reader for Fake {
    fn uids_between(&mut self, first: u32, last: u32) -> Result<Vec<u32>, String> {
        let mut w = self.world.lock().unwrap();
        if w.fail_search {
            return Err("search refused".into());
        }
        let found: Vec<u32> = w.boxes.get(&self.selected).map(|b| b.msgs.iter().map(|m| m.uid).filter(|u| *u >= first && *u <= last).collect()).unwrap_or_default();
        let gone = std::mem::take(&mut w.vanish_after_search);
        if !gone.is_empty() {
            w.boxes.get_mut(&self.selected).unwrap().msgs.retain(|m| !gone.contains(&m.uid));
        }
        Ok(found)
    }
    fn fetch(&mut self, first: u32, last: u32) -> Result<Vec<super::paging::Fetched>, String> {
        use super::paging::Fetched;
        let w = self.world.lock().unwrap();
        let mut out: Vec<Fetched> = w.boxes[&self.selected]
            .msgs
            .iter()
            .filter(|m| m.uid >= first && m.uid <= last)
            .map(|m| Fetched { uid: m.uid, header: (!w.incomplete.contains(&m.uid)).then(|| m.clone()) })
            .collect();
        // A flag update the server volunteers for a UID nobody asked about.
        out.extend(w.volunteer.iter().map(|u| Fetched { uid: *u, header: None }));
        self.fetched.fetch_add(out.iter().filter(|f| f.header.is_some()).count(), std::sync::atomic::Ordering::SeqCst);
        Ok(out)
    }
}

struct FakeConnector(Shared, Arc<std::sync::atomic::AtomicUsize>);
impl Connector for FakeConnector {
    fn open(&self, _: &Account) -> Result<Box<dyn MailSource>, String> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Box::new(Fake::new(&self.0)))
    }
}

struct Dir(std::path::PathBuf);
impl Dir {
    fn new(tag: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("mail-index-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mail(uid: u32, from: &str, date: i64) -> Header {
    Header {
        uid,
        from_count: 1,
        from_fields: 1,
        message_id: format!("m{uid}-{date}@x"),
        thread_key: format!("m{uid}-{date}@x"),
        from: from.into(),
        to: vec!["me@example.org".into()],
        subject: "hello".into(),
        internal_date: date,
        size: 100 + uid,
        auth_results: vec![format!("{SERVER}; dmarc=pass header.from={}", from.rsplit('@').next().unwrap_or(""))],
        auth_above_received: true,
        received_by: Some(SERVER.into()),
        received_at: Some(date),
        ..Header::default()
    }
}

fn sent(uid: u32, to: &str) -> Header {
    Header { from: "me@example.org".into(), to: vec![to.into()], auth_results: vec![], ..mail(uid, "me@example.org", T - 1000) }
}

fn account() -> Account {
    Account { id: "a1".into(), email: "me@example.org".into(), imap_server: "imap.hostinger.com".into(), imap_port: 993, ..Account::default() }
}

fn view() -> AccountView {
    AccountView::of(&account())
}

struct Rig {
    _dir: Dir,
    world: Shared,
    db: Db,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let dir = Dir::new(tag);
        let db = Db::open(&dir.0.join("mail-index.db")).unwrap();
        db.set_enabled(true).unwrap();
        Rig { _dir: dir, world: Arc::new(Mutex::new(World::default())), db }
    }
    fn sync(&self) -> Result<usize, String> {
        let mut src = Fake::new(&self.world);
        sync_account(&self.db, &view(), &["me@example.org".to_string()], &mut src, T, self.db.state().unwrap().1).map(|r| r.new_signals)
    }
    fn pending(&self) -> Vec<Value> {
        self.db.pending(50).unwrap()
    }
    fn add(&self, mailbox: &str, h: Header) {
        self.world.lock().unwrap().put(mailbox, h);
    }
    fn senders(&self) -> Vec<String> {
        self.pending().iter().map(|s| s["sender"].as_str().unwrap().to_string()).collect()
    }
    fn state(&self) -> Vec<i64> {
        ["messages", "correspondents", "pending_signals", "cursors"].iter().map(|t| self.db.count(t)).collect()
    }
}

fn adapter(tag: &str) -> (Dir, MailAdapter, Shared) {
    let dir = Dir::new(tag);
    let world: Shared = Arc::new(Mutex::new(World::default()));
    let a = MailAdapter::new(&dir.0.join("email.json"), Box::new(FakeConnector(world.clone(), Default::default())));
    (dir, a, world)
}

fn call(a: &MailAdapter, m: &str, p: Value) -> Value {
    let acct = account();
    a.call(m, &p, &[acct.clone()], &|_| Ok(acct.clone())).unwrap()
}

// 1
#[test]
fn off_by_default_nothing_is_read_or_kept() {
    let (dir, a, world) = adapter("off");
    world.lock().unwrap().put("INBOX", mail(1, "x@x.org", T));
    assert_eq!(call(&a, method::SYNC, json!({}))["status"], "disabled");
    assert_eq!(call(&a, method::PENDING, json!({"limit": 10}))["signals"], json!([]));
    assert_eq!(call(&a, method::ACK, json!({"identities": ["x"]}))["acked"], 0);
    assert_eq!(call(&a, method::ADAPTER_DESCRIBE, json!({}))["enabled"], false);
    let file = dir.0.join("mail-index.db");
    if file.exists() {
        let db = Db::open(&file).unwrap();
        assert_eq!(db.state_rows(), 0);
    }
}

// 2
#[test]
fn the_first_sync_is_silent_and_a_later_mail_is_one_signal() {
    let r = Rig::new("first");
    for u in 1..=3 {
        r.add("INBOX", mail(u, "old@x.org", T - 5000));
    }
    assert_eq!(r.sync().unwrap(), 0);
    assert!(r.pending().is_empty());
    r.add("INBOX", mail(4, "new@x.org", T));
    assert_eq!(r.sync().unwrap(), 1);
    assert_eq!(r.sync().unwrap(), 0);
    let p = r.pending();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0]["kind"], "mail.new");
    assert_eq!(p[0]["uid"], 4);
}

// 3
#[test]
fn known_needs_both_written_to_and_a_pass() {
    let r = Rig::new("known");
    r.add("Sent", sent(1, "friend@x.org"));
    r.add("Sent", sent(2, "ghost@x.org"));
    r.sync().unwrap();
    // First sync is silent, so these arrive after it.
    let mut written_no_pass = mail(1, "friend@x.org", T);
    written_no_pass.auth_results = vec![format!("{SERVER}; dmarc=fail")];
    let pass_not_written = mail(2, "stranger@x.org", T + 1);
    let both = mail(3, "friend@x.org", T + 2);
    for h in [written_no_pass, pass_not_written, both] {
        r.add("INBOX", h);
    }
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["stranger", "stranger", "known"]);
}

// 4
#[test]
fn a_forged_authentication_results_header_is_a_stranger() {
    let r = Rig::new("forged");
    r.add("Sent", sent(1, "friend@x.org"));
    r.sync().unwrap();
    let mut wrong_id = mail(1, "friend@x.org", T);
    wrong_id.auth_results = vec!["evil.net; dmarc=pass".into()];
    let mut lower = mail(2, "friend@x.org", T + 1);
    lower.auth_results = vec![format!("{SERVER}; dmarc=fail"), format!("{SERVER}; dmarc=pass")];
    let mut suffix = mail(3, "friend@x.org", T + 2);
    suffix.auth_results = vec![format!("{SERVER}.evil.example; dmarc=pass")];
    let control = mail(4, "friend@x.org", T + 3);
    for h in [wrong_id, lower, suffix, control] {
        r.add("INBOX", h);
    }
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["stranger", "stranger", "stranger", "known"]);
    let auths: Vec<String> = r.pending().iter().map(|s| s["authenticated"].as_str().unwrap().into()).collect();
    assert_eq!(auths, vec!["unknown", "fail", "unknown", "pass"]);
}

// 5
#[test]
fn a_crash_between_any_two_writes_changes_nothing_and_each_mail_comes_once() {
    let mut writes_seen = 0;
    for n in 0..60 {
        let r = Rig::new(&format!("crash{n}"));
        r.add("INBOX", mail(1, "old@x.org", T - 9000));
        r.add("Sent", sent(1, "friend@x.org"));
        r.sync().unwrap();
        let before = r.state();
        for u in 2..=4 {
            r.add("INBOX", mail(u, "new@x.org", T + u as i64));
        }
        r.add("Sent", sent(2, "other@x.org"));
        r.db.fault.set(n);
        match r.sync() {
            Err(_) => {
                assert_eq!(r.state(), before, "a failed sync at write {n} left something behind");
                assert!(r.pending().is_empty());
            }
            Ok(_) => {
                writes_seen = n;
                break;
            }
        }
        r.db.fault.set(-1);
        assert_eq!(r.sync().unwrap(), 3, "the retry after a crash at write {n}");
        assert_eq!(r.sync().unwrap(), 0);
        let mut uids: Vec<u64> = r.pending().iter().map(|s| s["uid"].as_u64().unwrap()).collect();
        uids.sort();
        assert_eq!(uids, vec![2, 3, 4]);
    }
    assert!(writes_seen > 8, "the sync made only {writes_seen} writes, so the injection did not reach them all");
}

// 6
#[test]
fn pending_is_stable_and_ack_is_exact() {
    let r = Rig::new("ack");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    for u in 2..=5 {
        r.add("INBOX", mail(u, "new@x.org", T + u as i64));
    }
    r.sync().unwrap();
    assert_eq!(r.pending(), r.pending());
    assert_eq!(r.db.pending(2).unwrap().len(), 2);
    let ids: Vec<String> = r.pending().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    let half = vec![ids[0].clone(), ids[1].clone(), "mail/none/INBOX/1/99".to_string()];
    assert_eq!(r.db.ack(&half).unwrap(), 2);
    assert_eq!(r.db.ack(&half).unwrap(), 0);
    let left: Vec<String> = r.pending().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(left, ids[2..].to_vec());
}

// 7
#[test]
fn switching_off_deletes_every_table() {
    let (dir, a, world) = adapter("switch");
    {
        let mut w = world.lock().unwrap();
        w.put("INBOX", mail(1, "old@x.org", T - 9000));
        w.put("Sent", sent(1, "friend@x.org"));
    }
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    call(&a, method::SYNC, json!({}));
    world.lock().unwrap().put("INBOX", mail(2, "new@x.org", T));
    assert_eq!(call(&a, method::SYNC, json!({}))["new_signals"], 1);
    let db = Db::open(&dir.0.join("mail-index.db")).unwrap();
    assert!(db.count("messages") > 0 && db.count("correspondents") > 0 && db.count("pending_signals") > 0 && db.count("cursors") > 0);
    drop(db);
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": false}));
    let db = Db::open(&dir.0.join("mail-index.db")).unwrap();
    assert_eq!(db.state_rows(), 0);
    assert_eq!(call(&a, method::SYNC, json!({}))["status"], "disabled");
}

// 8
#[test]
fn a_uidvalidity_change_matches_what_the_server_keeps_stable() {
    let r = Rig::new("uv");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    // Two messages with one timestamp, after the first sync.
    let (a, b) = (mail(2, "a@x.org", T), mail(3, "b@x.org", T));
    r.add("INBOX", a.clone());
    r.add("INBOX", b.clone());
    assert_eq!(r.sync().unwrap(), 2);
    let ids: Vec<String> = r.pending().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    r.db.ack(&ids).unwrap();
    // The server renumbers: same mails, new UIDVALIDITY and UIDs, and an older mail arrives late.
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        for (i, m) in inbox.msgs.iter_mut().enumerate() {
            m.uid = 101 + i as u32;
        }
    }
    let mut late = mail(200, "late@x.org", T - 500);
    late.message_id = "late@x".into();
    r.add("INBOX", late);
    assert_eq!(r.sync().unwrap(), 1, "only the late mail is new");
    let p = r.pending();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0]["uid"], 200);
    assert_eq!(p[0]["needs_review"], false);
    assert_eq!(r.sync().unwrap(), 0);
    // A mail that agrees on date and size but not message id is unclear.
    let ids: Vec<String> = r.pending().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect();
    r.db.ack(&ids).unwrap();
    let kept = mail(300, "k@x.org", T + 50);
    r.add("INBOX", kept.clone());
    r.sync().unwrap();
    r.db.ack(&r.pending().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap();
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 3;
        for m in inbox.msgs.iter_mut() {
            m.uid += 1000;
            if m.message_id == kept.message_id {
                m.message_id = "rewritten@x".into();
            }
        }
    }
    assert_eq!(r.sync().unwrap(), 1);
    let p = r.pending();
    assert_eq!(p[0]["needs_review"], true);
    assert_eq!(p[0]["from"], "k@x.org");
}

// 9
#[cfg(target_os = "linux")]
#[test]
fn a_minds_token_is_refused_on_every_method() {
    use yantrik_service_sdk::ServiceHandler as _;
    let handler = crate::EmailHandler::new();
    let mind = yantrik_service_sdk::PeerCred { pid: std::process::id() as i32, uid: 0, gid: 0, the_mind: true };
    for m in [method::ADAPTER_DESCRIBE, method::ADAPTER_SET_ENABLED, method::SYNC, method::PENDING, method::ACK, method::TEXT_FOR_JUDGE] {
        for peer in [Some(mind), None] {
            let e = handler.handle_from(m, json!({"on": true, "limit": 1, "identities": []}), peer).unwrap_err();
            assert_eq!(e.code, -32001, "{m}: {}", e.message);
            assert!(e.message.contains("shell only"), "{m}: {}", e.message);
        }
        assert_eq!(handler.handle(m, json!({})).unwrap_err().code, -32001);
    }
}

// 10
#[test]
fn list_mail_is_marked_and_the_persons_own_address_is_self() {
    let raw = |extra: &str| format!("From: a@x.org\r\nSubject: s\r\n{extra}\r\n").into_bytes();
    let h = |extra: &str| parse_headers(1, String::new(), T, 10, &raw(extra));
    assert!(h("List-Id: <l.x.org>\r\n").list_mail);
    assert!(h("List-Unsubscribe: <mailto:u@x.org>\r\n").list_mail);
    assert!(h("Precedence: bulk\r\n").list_mail);
    assert!(h("Precedence: list\r\n").list_mail);
    assert!(!h("Precedence: first-class\r\n").list_mail);
    assert!(!h("").list_mail);
    let long = format!("Subject: {}\r\n\r\n", "s".repeat(500));
    assert_eq!(parse_headers(1, String::new(), T, 10, long.as_bytes()).subject.chars().count(), 300);

    let r = Rig::new("self");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    let mut list = mail(2, "news@x.org", T);
    list.list_mail = true;
    r.add("INBOX", list);
    r.add("INBOX", mail(3, "me@example.org", T + 1));
    r.sync().unwrap();
    let p = r.pending();
    assert_eq!(p[0]["list_mail"], true);
    assert_eq!(p[1]["list_mail"], false);
    assert_eq!(p[1]["sender"], "self");
    assert_eq!(p[0]["sender"], "stranger");
}

// Bounds and failures.
#[test]
fn a_sync_reads_at_most_500_and_says_more_and_one_failing_account_stops_nobody() {
    let r = Rig::new("bounds");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    for u in 2..=701 {
        r.add("INBOX", mail(u, "n@x.org", T + u as i64));
    }
    let mut src = Fake::new(&r.world);
    let rep = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!((rep.new_signals, rep.more), (500, true));
    let rep = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!((rep.new_signals, rep.more), (200, false));

    let (_d, a, world) = adapter("fail");
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().fail = true;
    let out = call(&a, method::SYNC, json!({}));
    assert_eq!(out["accounts"][0]["ok"], false);
    let d = call(&a, method::ADAPTER_DESCRIBE, json!({}));
    assert!(d["accounts"][0]["last_error"].is_string());
}

// Review round 1, finding 1.
#[test]
fn self_is_proven_by_the_servers_pass_and_not_by_the_from_line() {
    let r = Rig::new("selfproof");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    let mut none = mail(2, "me@example.org", T);
    none.auth_results = vec![];
    let mut failing = mail(3, "me@example.org", T + 1);
    failing.auth_results = vec![format!("{SERVER}; dmarc=fail")];
    let real = mail(4, "me@example.org", T + 2);
    for h in [none, failing, real] {
        r.add("INBOX", h);
    }
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["stranger", "stranger", "self"]);
}

// Finding 2.
#[test]
fn a_renumbering_does_not_announce_mail_the_index_never_held() {
    let r = Rig::new("horizon");
    for u in 1..=400u32 {
        r.add("INBOX", mail(u, "old@x.org", T - 100_000 + u as i64 * 10));
    }
    assert_eq!(r.sync().unwrap(), 0);
    assert_eq!(r.db.count("messages"), 200);
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        for m in inbox.msgs.iter_mut() {
            m.uid += 5000;
        }
    }
    assert_eq!(r.sync().unwrap(), 0, "old mail was announced as new");
    assert!(r.pending().is_empty());
    assert_eq!(r.db.cursor("a1", "INBOX").unwrap().map(|c| (c.uidvalidity, c.last_uid, c.reconcile_below)), Some((2, 5400, 0)));
}

// Finding 3.
#[test]
fn a_reply_in_the_same_sync_as_the_first_mail_to_that_person_is_known() {
    let r = Rig::new("samesync");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.add("Sent", sent(1, "x@x.org"));
    r.add("INBOX", mail(2, "x@x.org", T));
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["known"]);
}

// Finding 4.
#[test]
fn switching_off_during_a_sync_wins() {
    let r = Rig::new("race");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.add("INBOX", mail(2, "new@x.org", T));
    let path = r._dir.0.join("mail-index.db");
    r.world.lock().unwrap().after_read = Some(Arc::new(move || {
        Db::open(&path).unwrap().set_enabled(false).unwrap();
    }));
    let mut src = Fake::new(&r.world);
    let rep = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert!(rep.disabled);
    assert_eq!(r.db.state_rows(), 0);
}

// Round 2, finding 1: a sync that began before a reset must not write after it.
#[test]
fn a_sync_that_began_before_a_reset_writes_nothing_and_opens_no_other_account() {
    let r = Rig::new("reset");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.add("INBOX", mail(2, "new@x.org", T));
    let path = r._dir.0.join("mail-index.db");
    r.world.lock().unwrap().after_read = Some(Arc::new(move || {
        let db = Db::open(&path).unwrap();
        db.set_enabled(false).unwrap();
        db.set_enabled(true).unwrap();
    }));
    let mut src = Fake::new(&r.world);
    let rep = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert!(rep.disabled, "the stale plan was written");
    assert_eq!(r.db.state_rows(), 0, "a reset mailbox was repopulated");
    assert!(r.pending().is_empty());

    // Two accounts: after the switch goes off during the first, the second is never opened.
    let dir = Dir::new("reset2");
    let world: Shared = Arc::new(Mutex::new(World::default()));
    let opens: Arc<std::sync::atomic::AtomicUsize> = Default::default();
    let a = MailAdapter::new(&dir.0.join("email.json"), Box::new(FakeConnector(world.clone(), opens.clone())));
    call2(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
    let path = dir.0.join("mail-index.db");
    world.lock().unwrap().after_read = Some(Arc::new(move || {
        Db::open(&path).unwrap().set_enabled(false).unwrap();
    }));
    let (one, two) = (account(), Account { id: "a2".into(), email: "me2@example.org".into(), ..account() });
    let out = a.call(method::SYNC, &json!({}), &[one.clone(), two.clone()], &|id| Ok(if id == "a1" { one.clone() } else { two.clone() })).unwrap();
    assert_eq!(out["status"], "disabled");
    assert_eq!(opens.load(std::sync::atomic::Ordering::SeqCst), 1, "the second account was opened after the switch went off");
}

fn call2(a: &MailAdapter, m: &str, p: Value) -> Value {
    call(a, m, p)
}

// Round 2, finding 2: a renumbering with a gap announces nothing twice and nothing never.
#[test]
fn a_renumbering_with_more_than_500_new_mails_reconciles_over_two_calls() {
    let r = Rig::new("gap");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.world.lock().unwrap().boxes.get_mut("INBOX").unwrap().uv = 2;
    for u in 2..=502u32 {
        r.add("INBOX", mail(u, "n@x.org", T + u as i64));
    }
    let mut src = Fake::new(&r.world);
    let first = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!((first.new_signals, first.more), (500, true));
    assert!(r.db.count("messages") >= 501, "the old index must stay until the gap is closed");
    let second = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!((second.new_signals, second.more), (1, false));
    let third = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!(third.new_signals, 0);
    assert_eq!(r.db.count("pending_signals"), 501, "each mail once");
    let old: i64 = r.db.conn.query_row("SELECT COUNT(*) FROM pending_signals WHERE uid=2 AND uidvalidity=2 OR (uid=1 AND uidvalidity=2)", [], |x| x.get(0)).unwrap();
    assert_eq!(old, 1, "uid 2 is a new mail and the renumbered old mail is not announced");
}

// Round 2, finding 3: at the horizon the date cannot say old from late.
#[test]
fn mail_at_the_horizon_is_asked_about_and_not_announced_as_fresh() {
    let r = Rig::new("horizon-eq");
    for u in 1..=201u32 {
        r.add("INBOX", mail(u, "old@x.org", T - 5000));
    }
    assert_eq!(r.sync().unwrap(), 0);
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        for m in inbox.msgs.iter_mut() {
            m.uid += 1000;
        }
    }
    r.sync().unwrap();
    let p = r.pending();
    assert_eq!(p.len(), 1, "exactly the one never-indexed mail at the boundary: {p:?}");
    assert_eq!(p[0]["needs_review"], true);
    assert_eq!(p[0]["uid"], 1001, "the oldest of the 201, the one outside the indexed 200");
}

// Round 3, finding 1: the whole call says `restarted` when the switch is on again, and the next
// sync is the silent first sync.
#[test]
fn a_call_that_was_reset_underneath_it_says_restarted_and_the_next_sync_is_silent() {
    let dir = Dir::new("restarted");
    let world: Shared = Arc::new(Mutex::new(World::default()));
    let a = MailAdapter::new(&dir.0.join("email.json"), Box::new(FakeConnector(world.clone(), Default::default())));
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
    call(&a, method::SYNC, json!({}));
    world.lock().unwrap().put("INBOX", mail(2, "new@x.org", T));
    let path = dir.0.join("mail-index.db");
    world.lock().unwrap().after_read = Some(Arc::new(move || {
        let db = Db::open(&path).unwrap();
        db.set_enabled(false).unwrap();
        db.set_enabled(true).unwrap();
    }));
    assert_eq!(call(&a, method::SYNC, json!({}))["status"], "restarted");
    world.lock().unwrap().after_read = None;
    assert_eq!(call(&a, method::PENDING, json!({}))["signals"], json!([]));
    let again = call(&a, method::SYNC, json!({}));
    assert_eq!(again["new_signals"], 0, "the first sync after a reset announces nothing");
}

// Round 3, finding 2: the cap states its uncertainty and stops.
#[test]
fn a_renumbering_that_never_reaches_known_ground_stops_at_the_cap_and_says_so() {
    let (_dir, a, world) = adapter("cap");
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
    call(&a, method::SYNC, json!({}));
    {
        let mut w = world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        inbox.msgs.clear();
        for u in 1..=6000u32 {
            inbox.msgs.push(mail(u, "n@x.org", T + u as i64));
        }
    }
    let mut total = 0;
    for _ in 0..30 {
        let out = call(&a, method::SYNC, json!({}));
        total += out["new_signals"].as_u64().unwrap();
        if out["more"] == false {
            break;
        }
    }
    assert_eq!(total, 5000, "nothing beyond the cap is announced");
    let d = call(&a, method::ADAPTER_DESCRIBE, json!({}));
    assert_eq!(d["accounts"][0]["rollover_unreconciled"], json!(["INBOX"]));
    assert_eq!(call(&a, method::SYNC, json!({}))["new_signals"], 0);
}

// Round 3, finding 4: a pass is for this message's From domain.
#[test]
fn a_pass_for_another_domain_or_for_a_message_with_two_froms_is_not_a_pass() {
    let r = Rig::new("hdrfrom");
    r.add("Sent", sent(1, "friend@x.org"));
    r.sync().unwrap();
    let mut other = mail(1, "friend@x.org", T);
    other.auth_results = vec![format!("{SERVER}; dmarc=pass header.from=a.example")];
    let mut none = mail(2, "friend@x.org", T + 1);
    none.auth_results = vec![format!("{SERVER}; dmarc=pass")];
    let mut two = mail(3, "friend@x.org", T + 2);
    two.from_count = 2;
    let ok = mail(4, "friend@x.org", T + 3);
    for h in [other, none, two, ok] {
        r.add("INBOX", h);
    }
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["stranger", "stranger", "stranger", "known"]);
}

// Round 3 (corrected): a match or an old date classifies one row and never ends the scan.
fn both_orderings(old_unchanged: bool) {
    let r = Rig::new(if old_unchanged { "scan-a" } else { "scan-b" });
    let old = mail(1, "old@x.org", T - 9000);
    r.add("INBOX", old.clone());
    r.sync().unwrap();
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        inbox.msgs.clear();
        for u in 1..=501u32 {
            inbox.msgs.push(mail(u, "n@x.org", T + u as i64));
        }
        // UID 502: the old message under a high number, or a different message dated before the horizon.
        let top = if old_unchanged { Header { uid: 502, ..old } } else { mail(502, "z@x.org", T - 20_000) };
        inbox.msgs.push(top);
    }
    let mut src = Fake::new(&r.world);
    let one = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert!(one.more, "call one must report more");
    let two = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert!(!two.more);
    assert_eq!(one.new_signals + two.new_signals, 501, "all 501 new mails, UIDs 1 and 2 included");
    let three = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!((three.new_signals, three.more), (0, false), "call three is quiet");
    let distinct: i64 = r.db.conn.query_row("SELECT COUNT(DISTINCT id) FROM pending_signals", [], |x| x.get(0)).unwrap();
    assert_eq!(distinct, 501);
    let low: i64 = r.db.conn.query_row("SELECT COUNT(*) FROM pending_signals WHERE uid IN (1,2)", [], |x| x.get(0)).unwrap();
    assert_eq!(low, 2);
}

#[test]
fn the_scan_recovers_uids_1_and_2_when_the_old_message_sits_at_the_top() {
    both_orderings(true);
}

#[test]
fn the_scan_recovers_uids_1_and_2_when_a_pre_horizon_message_sits_at_the_top() {
    both_orderings(false);
}

// Round 4, finding 1: sparse UIDs and the read budget.
#[test]
fn a_sparse_mailbox_is_scanned_to_its_end_and_reads_only_what_it_keeps() {
    let r = Rig::new("sparse");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        inbox.msgs.clear();
        inbox.msgs.push(mail(2, "n@x.org", T + 2));
        for u in 2_000_000..2_000_500u32 {
            inbox.msgs.push(mail(u, "n@x.org", T + u as i64));
        }
    }
    let mut src = Fake::new(&r.world);
    let one = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert!(one.more);
    let two = sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!(one.new_signals + two.new_signals, 501, "UID 2 sits far below the rest and must be found");
    // The marker clears only when the source confirms nothing lies lower.
    sync_account(&r.db, &view(), &[], &mut src, T, r.db.state().unwrap().1).unwrap();
    assert_eq!(r.db.cursor("a1", "INBOX").unwrap().map(|c| (c.reconcile_below, c.unreconciled)), Some((0, false)));

    // 1,000 UIDs present: a page of 500 fetches 500 headers, not 1,000.
    let world: Shared = Arc::new(Mutex::new(World::default()));
    for u in 1..=1000u32 {
        world.lock().unwrap().put("INBOX", mail(u, "n@x.org", T + u as i64));
    }
    let mut f = { let mut f = Fake::new(&world); f.selected = "INBOX".into(); f };
    let page = f.before(2001, 500).unwrap();
    assert_eq!(page.len(), 500);
    assert_eq!(f.fetched.load(std::sync::atomic::Ordering::SeqCst), 500);
    assert!(f.before(1, 500).unwrap().is_empty(), "nothing lies below UID 1");
}

// Finding 2: every From field counts.
#[test]
fn two_from_fields_are_two_senders_and_nothing_is_vouched_for() {
    let raw = b"From: a@a.example\r\nFrom: b@b.example\r\nSubject: s\r\nAuthentication-Results: mx.example.org; dmarc=pass header.from=a.example\r\n\r\n";
    let h = parse_headers(1, String::new(), T, 10, raw);
    assert_eq!(h.from_count, 2);
    assert_eq!(super::auth::authenticated(&h, super::profiles::for_host("imap.hostinger.com")), super::auth::Auth::Unknown);
}

// Finding 3: asking for what is already so does not start a new generation.
#[test]
fn switching_on_again_keeps_the_generation_and_every_off_starts_a_new_one() {
    let r = Rig::new("gen");
    let g = r.db.state().unwrap();
    assert!(g.0);
    r.db.set_enabled(true).unwrap();
    assert_eq!(r.db.state().unwrap(), g, "a repeated on");
    r.db.set_enabled(false).unwrap();
    let off = r.db.state().unwrap();
    assert!(!off.0 && off.1 > g.1);
    r.db.set_enabled(false).unwrap();
    assert!(r.db.state().unwrap().1 > off.1, "every off");
    let before_on = r.db.state().unwrap().1;
    r.db.set_enabled(true).unwrap();
    assert!(r.db.state().unwrap().1 > before_on, "off then on is new");
}

// Round 4: a failed search is an error for the call, never an empty page.
#[test]
fn a_failed_search_leaves_the_cursor_and_the_old_rows_alone() {
    let r = Rig::new("searchfail");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        inbox.msgs.clear();
        for u in 1..=600u32 {
            inbox.msgs.push(mail(u, "n@x.org", T + u as i64));
        }
    }
    let first = r.sync().unwrap();
    assert_eq!(first, 500);
    let before = (r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages"));
    r.world.lock().unwrap().fail_search = true;
    assert!(r.sync().is_err(), "the failure must be reported");
    assert_eq!((r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages")), before);
    r.world.lock().unwrap().fail_search = false;
    assert_eq!(r.sync().unwrap(), 100, "the marker kept its place");
}

// Round 4: one From field naming two mailboxes is two senders too.
#[test]
fn one_from_field_naming_two_mailboxes_is_not_vouched_for() {
    let raw = b"From: a@a.example, b@b.example\r\nSubject: s\r\n\r\n";
    assert_eq!(parse_headers(1, String::new(), T, 10, raw).from_count, 2);
}

// Round 4: a repeated "on" between a sync's start and its writes does not make the plan stale.
#[test]
fn a_repeated_on_during_a_sync_does_not_stale_it() {
    let r = Rig::new("repeat-on");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.add("INBOX", mail(2, "new@x.org", T));
    let path = r._dir.0.join("mail-index.db");
    r.world.lock().unwrap().after_read = Some(Arc::new(move || {
        Db::open(&path).unwrap().set_enabled(true).unwrap();
    }));
    assert_eq!(r.sync().unwrap(), 1, "the plan was written");
}

// Round 5, finding 1: a page that lost UIDs between search and fetch is an error, not the end.
#[test]
fn a_page_that_vanished_between_search_and_fetch_is_retried_not_taken_as_the_end() {
    struct Gone;
    impl super::paging::Reader for Gone {
        fn uids_between(&mut self, _: u32, _: u32) -> Result<Vec<u32>, String> {
            Ok(vec![2, 4, 5])
        }
        fn fetch(&mut self, _: u32, _: u32) -> Result<Vec<super::paging::Fetched>, String> {
            Ok(Vec::new())
        }
    }
    assert!(super::paging::page_below(&mut Gone, 6, 2).is_err());

    let r = Rig::new("vanish");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    {
        let mut w = r.world.lock().unwrap();
        let inbox = w.boxes.get_mut("INBOX").unwrap();
        inbox.uv = 2;
        inbox.msgs.clear();
        for u in 1..=600u32 {
            inbox.msgs.push(mail(u, "n@x.org", T + u as i64));
        }
    }
    assert_eq!(r.sync().unwrap(), 500);
    let before = (r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages"));
    r.world.lock().unwrap().vanish_after_search = (50..=100).collect();
    assert!(r.sync().is_err());
    assert_eq!((r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages")), before, "the marker and old rows stay");
    assert_eq!(r.sync().unwrap(), 49, "the retry finds what remains, once");
    r.sync().unwrap();
    assert_eq!(r.db.cursor("a1", "INBOX").unwrap().map(|c| c.reconcile_below), Some(0));
}

// Finding 2: an empty second From field is still a second From field.
#[test]
fn an_empty_second_from_field_is_not_a_single_sender() {
    let raw = b"From: a@a.example\r\nFrom: \r\nSubject: s\r\nAuthentication-Results: mx.example.org; dmarc=pass header.from=a.example\r\n\r\n";
    let h = parse_headers(1, String::new(), T, 10, raw);
    assert_eq!((h.from_count, h.from_fields), (1, 2));
    assert!(!h.single_sender());

    let r = Rig::new("emptyfrom");
    r.add("Sent", sent(1, "a@a.example"));
    r.sync().unwrap();
    r.add("INBOX", Header { uid: 1, internal_date: T, size: 9, ..h });
    r.sync().unwrap();
    assert_eq!(r.senders(), vec!["stranger"]);
    assert_eq!(r.pending()[0]["authenticated"], "unknown");
}

// Finding 3: an index that cannot be opened is an error, not a clean disabled adapter.
#[test]
fn an_unreadable_index_is_reported_and_a_missing_one_is_clean() {
    let (dir, a, _world) = adapter("unreadable");
    assert_eq!(call(&a, method::ADAPTER_DESCRIBE, json!({}))["enabled"], false);
    std::fs::write(dir.0.join("mail-index.db"), b"this is not a sqlite database at all, not even close").unwrap();
    let acct = account();
    let e = a.call(method::ADAPTER_DESCRIBE, &json!({}), &[acct.clone()], &|_| Ok(acct.clone())).unwrap_err();
    assert!(e.message.contains("mail index"), "{}", e.message);
}

// Round 5 A: the forward read has the same rule.
#[test]
fn a_forward_read_with_an_incomplete_record_does_not_move_the_cursor() {
    let r = Rig::new("fwd");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    for u in 2..=4u32 {
        r.add("INBOX", mail(u, "n@x.org", T + u as i64));
    }
    r.world.lock().unwrap().incomplete = vec![3];
    let before = (r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages"), r.db.count("pending_signals"));
    assert!(r.sync().is_err(), "an incomplete listed record fails the read");
    assert_eq!((r.db.cursor("a1", "INBOX").unwrap(), r.db.count("messages"), r.db.count("pending_signals")), before);
    r.world.lock().unwrap().incomplete.clear();
    assert_eq!(r.sync().unwrap(), 3, "the retry announces each mail once, the passed one included");
    assert_eq!(r.sync().unwrap(), 0);
}

#[test]
fn a_record_for_a_uid_nobody_asked_about_changes_nothing() {
    let r = Rig::new("volunteer");
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    r.sync().unwrap();
    r.add("INBOX", mail(2, "n@x.org", T));
    r.world.lock().unwrap().volunteer = vec![1, 77];
    assert_eq!(r.sync().unwrap(), 1);
    assert_eq!(r.db.cursor("a1", "INBOX").unwrap().map(|c| c.last_uid), Some(2));
}

#[test]
fn a_record_without_its_date_size_or_header_block_is_missing() {
    use super::source::record;
    let raw: &[u8] = b"From: a@a.example\r\nSubject: s\r\n\r\n";
    assert!(record(1, String::new(), Some(raw), Some(T), Some(9)).header.is_some());
    assert!(record(1, String::new(), None, Some(T), Some(9)).header.is_none(), "no header block");
    assert!(record(1, String::new(), Some(raw), None, Some(9)).header.is_none(), "no internal date");
    assert!(record(1, String::new(), Some(raw), Some(T), None).header.is_none(), "no size");
}

// Round 5 B: one raw From field naming one mailbox, or no sender is vouched for.
#[test]
fn only_one_from_field_naming_one_mailbox_can_be_vouched_for() {
    let pass = |t: i64| format!("Authentication-Results: {SERVER}; dmarc=pass header.from=a.example\r\n{}", received_line(SERVER, t));
    let cases: [(&str, bool); 5] = [
        ("From: a@a.example\r\n", true),
        ("From: a@a.example\r\nFrom: \r\n", false),
        ("From: a@a.example\r\nFrom: b@a.example\r\n", false),
        ("From: a@a.example, b@a.example\r\n", false),
        ("From: team: a@a.example;\r\n", false),
    ];
    for (i, (from, vouched)) in cases.iter().enumerate() {
        let raw = format!("{from}Subject: s\r\n{}\r\n", pass(T + i as i64));
        let h = parse_headers(1, String::new(), T + i as i64, 10 + i as u32, raw.as_bytes());
        assert_eq!(h.single_sender(), *vouched, "{from:?}");
        let r = Rig::new(&format!("from{i}"));
        r.add("Sent", sent(1, "a@a.example"));
        r.sync().unwrap();
        r.add("INBOX", Header { uid: 1, ..h });
        r.sync().unwrap();
        let p = r.pending();
        assert_eq!(p[0]["authenticated"], if *vouched { "pass" } else { "unknown" }, "{from:?}");
        assert_eq!(p[0]["sender"], if *vouched { "known" } else { "stranger" }, "{from:?}");
    }
}

// Round 5 C: a storage error is an error.
#[test]
fn an_unreadable_stored_signal_and_other_unreadable_state_are_errors() {
    let r = Rig::new("storage");
    r.db.conn.execute("INSERT INTO pending_signals VALUES ('x','mail','a1','INBOX',1,1,'not json',1)", []).unwrap();
    assert!(r.db.pending(10).is_err(), "a row that cannot be parsed is not skipped");
    r.db.conn.execute("DELETE FROM pending_signals", []).unwrap();

    r.db.conn.execute("DROP TABLE correspondents", []).unwrap();
    assert!(r.db.written_to("a1", "x@x.org").is_err());
    r.add("INBOX", mail(1, "old@x.org", T - 9000));
    assert!(r.sync().is_err(), "a failing correspondents read fails the account's sync");

    let r = Rig::new("storage2");
    r.db.conn.execute("DROP TABLE status", []).unwrap();
    assert!(r.db.status("a1").is_err());
}

// Round 6, finding 1: a record that is there is a message, whatever its header block says.
#[test]
fn a_header_block_that_does_not_parse_is_still_a_message() {
    use super::source::record;
    for block in [&b" folded from nowhere\r\nFrom: a@a.example\r\n\r\n"[..], &b" invalid\r\n\r\n"[..]] {
        let rec = record(1, String::new(), Some(block), Some(T), Some(9));
        let h = rec.header.expect("present but unreadable is a message, not a missing record");
        assert_eq!((h.uid, h.internal_date, h.size), (1, T, 9), "the envelope is kept");
        assert!(!h.single_sender() || h.from == "a@a.example", "an unparsed block names no sender");

        let r = Rig::new("malformed");
        r.add("INBOX", mail(1, "old@x.org", T - 9000));
        r.sync().unwrap();
        r.add("INBOX", Header { uid: 2, internal_date: T, size: 77, ..super::source::parse_headers(2, String::new(), T, 77, block) });
        r.add("INBOX", mail(3, "healthy@x.org", T + 1));
        assert_eq!(r.sync().unwrap(), 2, "the malformed mail and the later healthy one");
        assert_eq!(r.sync().unwrap(), 0, "and the cursor has moved past both");
        let p = r.pending();
        assert_eq!(p[0]["uid"], 2);
        assert_eq!(p[0]["sender"], "stranger");
        assert_eq!(p[0]["authenticated"], "unknown");
        assert_eq!(p[1]["uid"], 3);
        assert_eq!(r.db.cursor("a1", "INBOX").unwrap().map(|c| c.last_uid), Some(3));
    }
    let raw: &[u8] = b"From: a@a.example\r\n\r\n";
    assert!(record(1, String::new(), None, Some(T), Some(9)).header.is_none(), "no block sent");
    assert!(record(1, String::new(), Some(raw), None, Some(9)).header.is_none(), "no date sent");
    assert!(record(1, String::new(), Some(raw), Some(T), None).header.is_none(), "no size sent");
}

// Round 6, finding 2: a status belongs to the generation that started the sync.
fn reset_through_a_second_connection(path: &std::path::Path) {
    let db = Db::open(path).unwrap();
    db.set_enabled(false).unwrap();
    db.set_enabled(true).unwrap();
}

#[test]
fn a_sync_that_outlives_a_reset_leaves_no_status_in_the_new_generation() {
    for fails in [true, false] {
        let (dir, a, world) = adapter(if fails { "status-err" } else { "status-ok" });
        call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
        world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
        let path = dir.0.join("mail-index.db");
        let acct = account();
        let out = a
            .call(method::SYNC, &json!({}), &[acct.clone()], &|_| {
                reset_through_a_second_connection(&path);
                if fails {
                    Err(ServiceError { code: -32000, message: "resolver failed".into() })
                } else {
                    Ok(acct.clone())
                }
            })
            .unwrap();
        assert_eq!(out["status"], "restarted");
        let d = call(&a, method::ADAPTER_DESCRIBE, json!({}));
        assert!(d["accounts"][0]["last_error"].is_null(), "an old error in the new generation: {d}");
        assert!(d["accounts"][0]["last_sync"].is_null(), "an old sync time in the new generation: {d}");
    }
}

// Round 6, finding 3: whether the index is there can fail, and a failure is not "off".
#[cfg(target_os = "linux")]
#[test]
fn an_index_whose_presence_cannot_be_determined_is_an_error_not_off() {
    let (dir, a, _world) = adapter("symlink");
    let acct = account();
    let run = |m: &str, p: Value| a.call(m, &p, &[acct.clone()], &|_| Ok(acct.clone()));
    // No file at all: each answers its clean off value.
    assert_eq!(run(method::ADAPTER_DESCRIBE, json!({})).unwrap()["enabled"], false);
    assert_eq!(run(method::ADAPTER_SET_ENABLED, json!({"on": false})).unwrap()["enabled"], false);
    assert_eq!(run(method::SYNC, json!({})).unwrap()["status"], "disabled");
    assert_eq!(run(method::PENDING, json!({})).unwrap()["signals"], json!([]));
    // A link that points at itself: presence cannot be determined.
    std::os::unix::fs::symlink("mail-index.db", dir.0.join("mail-index.db")).unwrap();
    for (m, p) in [
        (method::ADAPTER_DESCRIBE, json!({})),
        (method::ADAPTER_SET_ENABLED, json!({"on": false})),
        (method::SYNC, json!({})),
        (method::PENDING, json!({})),
    ] {
        let e = run(m, p).unwrap_err();
        assert!(e.message.contains("mail index"), "{m}: {}", e.message);
    }
}

// Round 6 follow-up (Codex): `last_sync` is the last sync that went well. A first sync that fails
// has not synced, and a later failure keeps the time of the last success.
#[test]
fn a_failed_sync_never_sets_the_time_of_the_last_good_sync() {
    let (_dir, a, world) = adapter("first-fail");
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
    let status = |a: &MailAdapter| call(a, method::ADAPTER_DESCRIBE, json!({}))["accounts"][0].clone();

    world.lock().unwrap().fail = true;
    assert_eq!(call(&a, method::SYNC, json!({}))["accounts"][0]["ok"], false);
    let s = status(&a);
    assert!(s["last_error"].is_string(), "{s}");
    assert!(s["last_sync"].is_null(), "a first sync that failed is not a sync: {s}");

    world.lock().unwrap().fail = false;
    assert_eq!(call(&a, method::SYNC, json!({}))["accounts"][0]["ok"], true);
    let good = status(&a);
    assert!(good["last_sync"].is_i64(), "{good}");
    assert!(good["last_error"].is_null(), "{good}");

    world.lock().unwrap().fail = true;
    assert_eq!(call(&a, method::SYNC, json!({}))["accounts"][0]["ok"], false);
    let s = status(&a);
    assert_eq!(s["last_sync"], good["last_sync"], "a later failure keeps the last good time");
    assert!(s["last_error"].is_string(), "{s}");
}

/// A `Received` line written by `by` at `t`, in the form the provider uses.
fn received_line(by: &str, t: i64) -> String {
    let at = chrono::DateTime::from_timestamp(t, 0).unwrap().format("%a, %d %b %Y %H:%M:%S +0000");
    format!("Received: from relay.hostinger.io (relay.hostinger.io [192.0.2.10])\r\n\tby {by} (mx.hostinger.com) with ESMTPS id QUEUEID\r\n\tfor <me@account.example>; {at} (UTC)\r\n")
}

mod vouch;

// The text of one mail, for the judge.

fn raw_of(h: &Header, body: &str) -> Vec<u8> {
    format!("Message-ID: <{}>\r\nFrom: {}\r\nSubject: Pump hire\r\n\r\n{body}\r\n", h.message_id, h.from).into_bytes()
}

/// An adapter that is on and has announced mail 2; and the key the shell knows it by.
fn announced(tag: &str) -> (Dir, MailAdapter, Shared, String) {
    let (dir, a, world) = adapter(tag);
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    world.lock().unwrap().put("INBOX", mail(1, "x@x.org", T - 10));
    call(&a, method::SYNC, json!({}));
    let h = mail(2, "x@x.org", T);
    let raw = raw_of(&h, "Can you call me on Friday?");
    {
        let mut w = world.lock().unwrap();
        w.raw.insert(2, raw);
        w.put("INBOX", h);
    }
    call(&a, method::SYNC, json!({}));
    let id = call(&a, method::PENDING, json!({}))["signals"][0]["id"].as_str().unwrap().to_string();
    call(&a, method::ACK, json!({"identities": [id]}));
    (dir, a, world, yantrik_ipc_contracts::email::mail_key(&id))
}

fn text(a: &MailAdapter, key: &str) -> Value {
    call(a, method::TEXT_FOR_JUDGE, json!({ "key": key }))
}

#[test]
fn the_text_of_an_announced_mail_is_read_after_it_was_settled_and_nothing_of_it_is_kept() {
    let (dir, a, _world, key) = announced("text");
    let got = text(&a, &key);
    assert_eq!(got["status"], "text");
    assert_eq!(got["subject"], "Pump hire");
    assert!(got["body"].as_str().unwrap().contains("Can you call me on Friday?"));
    assert_eq!(got["cut"], false);
    for f in std::fs::read_dir(&dir.0).unwrap() {
        let bytes = std::fs::read(f.unwrap().path()).unwrap();
        assert!(!bytes.windows(11).any(|w| w == b"call me on "), "the body is in a file");
    }
}

#[test]
fn a_mail_that_is_not_surely_the_one_named_is_gone() {
    let (_dir, a, world, key) = announced("text-gone");
    assert_eq!(text(&a, "0000")["status"], "gone");
    // Another message under the number.
    let was = world.lock().unwrap().raw.insert(2, raw_of(&mail(9, "y@y.org", T), "Pay me")).unwrap();
    assert_eq!(text(&a, &key), json!({"status": "gone"}));
    world.lock().unwrap().raw.insert(2, was.clone());
    assert_eq!(text(&a, &key)["status"], "text");
    // The mailbox was renumbered.
    world.lock().unwrap().boxes.get_mut("INBOX").unwrap().uv = 7;
    assert_eq!(text(&a, &key)["status"], "gone");
    world.lock().unwrap().boxes.get_mut("INBOX").unwrap().uv = 1;
    // Deleted.
    world.lock().unwrap().raw.clear();
    assert_eq!(text(&a, &key)["status"], "gone");
    world.lock().unwrap().raw.insert(2, was);
    // The account points to another server now, or is taken out.
    let moved = Account { imap_server: "imap.elsewhere.org".into(), ..account() };
    let p = json!({ "key": key });
    assert_eq!(a.call(method::TEXT_FOR_JUDGE, &p, &[account()], &|_| Ok(moved.clone())).unwrap()["status"], "gone");
    assert_eq!(a.call(method::TEXT_FOR_JUDGE, &p, &[], &|_| Ok(account())).unwrap()["status"], "gone");
}

#[test]
fn off_gives_no_text_and_off_while_it_is_read_drops_it() {
    let (dir, a, world, key) = announced("text-off");
    let path = dir.0.join("mail-index.db");
    world.lock().unwrap().after_read = Some(Arc::new(move || Db::open(&path).unwrap().set_enabled(false).unwrap()));
    assert_eq!(text(&a, &key), json!({"status": "disabled"}));
    world.lock().unwrap().after_read = None;
    assert_eq!(text(&a, &key), json!({"status": "disabled"}));
}

#[test]
fn an_error_while_reading_a_mail_does_not_name_the_account() {
    let (_dir, a, world, key) = announced("text-err");
    world.lock().unwrap().fail = true;
    let e = a.call(method::TEXT_FOR_JUDGE, &json!({ "key": key }), &[account()], &|_| Ok(account())).unwrap_err();
    assert!(e.message.contains("server down") && !e.message.contains("me@example.org"), "{}", e.message);
}
