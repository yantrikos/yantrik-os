//! A random walk over the real agenda and the real notifications store (#1828, round 3).
//!
//! Mail comes, is judged so or so, is pressed, swept away, put away; a call is lost, the service is down or
//! restarts; the shell restarts; midnight passes; the clock is set back; the switch goes Off and On. A few
//! thousand steps with a fixed seed. After each **settled** step (the service is up and has been told):
//!
//! 1. what the service shows is exactly what `wanted` says now;
//! 2. every mail judged to matter that the person has not dealt with (and did not put away) is on a card or in
//!    the summary's count;
//! 3. with the switch Off, no card of mail is showing;
//! 4. what a mind may read of the store holds no thread and no word of a card.

use std::collections::VecDeque;
use std::sync::Mutex;

use chrono::Local;
use rusqlite::Connection;
use yantrik_brain::agenda::{store, Switches};
use yantrik_brain::ingest::{take, Authenticated, Labels, Privacy, Sender, Signal};
use yantrik_brain::judge::told;
use yantrik_companion::mail_judge::{self as judge, Asked, Courier, Memory, Owed, Ports, Pressed, Read, MAIL_CARD};

use yantrik_mail_walk_tests::mail_notice::{self, announce, Ready};
use yantrik_mail_walk_tests::store::Store;

const NS: &str = "mail/acct";
const THREADS: u64 = 14;
const DAY: f64 = 86_400.0;

/// xorshift64: the same walk every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// The ports of one walk: always allowed, a model is there, and it says what the walk scripted.
struct Ports4 {
    answers: Mutex<VecDeque<Asked>>,
}
impl Ports for Ports4 {
    fn may(&self) -> bool {
        true
    }
    fn model(&self) -> bool {
        true
    }
    fn text(&self, _identity: &str) -> Read {
        Read::Text { subject: "subject".into(), body: "body".into(), cut: false }
    }
    fn ask(&self, _question: &str) -> Asked {
        self.answers.lock().unwrap().pop_front().unwrap_or(Asked::Said(r#"{"asks":"reply","sure":1}"#.into()))
    }
}

struct World {
    conn: Connection,
    path: std::path::PathBuf,
    store: Store,
    mem: Memory,
    courier: Courier,
    owed: Owed,
    run: u64,
    /// The switch's own generation (its state file): counts Offs, and a restart does not change it.
    generation: u64,
    now: f64,
    up: bool,
    off: bool,
    next_mail: u64,
    rng: Rng,
    /// The desktop's mirror of the service, kept as the shell keeps it: what each poll says, applied.
    mirror: Mirror,
    /// Sets held back on the way, delivered later.
    late: Vec<serde_json::Value>,
    /// The mails that were granted an interrupt.
    interrupted: std::collections::HashSet<String>,
    /// The service cannot write its files.
    disk_bad: bool,
    /// The agenda cannot be read (its table is out of the way).
    db_bad: bool,
}

/// The desktop's mirror (`notifications.rs`, `apply`) as the walk holds it: the poll's `changed` replace by id,
/// and whatever the poll says went is dropped.
#[derive(Default)]
struct Mirror {
    items: Vec<yantrik_ipc_contracts::notifications::Notification>,
    revision: u64,
}

impl Mirror {
    fn poll(&mut self, store: &Store) {
        let since = store.since_for(self.revision, true);
        self.apply(since);
    }
    fn apply(&mut self, since: yantrik_ipc_contracts::notifications::Since) {
        since.apply_to(&mut self.items);
        self.revision = since.revision;
    }
    fn mail_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.items.iter().filter(|n| !n.dismissed).filter_map(|n| n.notice.as_ref()).map(|c| c.notice_id.clone()).filter(|id| mail_notice::is_mail_card(id)).collect();
        ids.sort();
        ids
    }
}

fn noon() -> f64 {
    let (_, start) = judge::day_of(1_800_000_000.0);
    start + 12.0 * 3600.0
}

impl World {
    fn new(seed: u64) -> World {
        let conn = Connection::open_in_memory().unwrap();
        yantrik_brain::ingest::migrate(&conn).unwrap();
        let path = std::env::temp_dir().join(format!("mail-walk-{}-{seed}", std::process::id()));
        for ext in ["json", "notices.json", "archive"] {
            let _ = std::fs::remove_file(path.with_extension(ext));
        }
        let path = path.with_extension("json");
        let owed = Owed::new(&std::env::temp_dir().join(format!("mail-walk-owed-{}-{seed}", std::process::id())));
        owed.settle();
        World { conn, store: Store::open(path.clone()), path, mem: Memory::new(), courier: Courier::new(), owed, run: 100, generation: 1, now: noon(), up: true, off: false, next_mail: 0, rng: Rng(seed), mirror: Mirror::default(), late: Vec::new(), interrupted: Default::default(), disk_bad: false, db_bad: false }
    }

    fn mail_comes(&mut self) {
        if self.off {
            return;
        }
        self.next_mail += 1;
        let sender = if self.rng.below(3) == 0 { Sender::Known } else { Sender::Stranger };
        let s = Signal {
            namespace: NS.into(),
            identity: format!("m{}", self.next_mail),
            kind: "mail.new".into(),
            at: self.now as i64 - self.rng.below(600) as i64,
            group_key: format!("g{}", self.rng.below(THREADS)),
            labels: Labels::outside("mail", Privacy::Private, sender, Authenticated::Pass, false),
            needs_review: false,
        };
        take(&self.conn, self.now, Switches { private: false, enabled: true }, &[s]).unwrap();
    }

    /// A pass of the clock thread, then the worker's turn.
    fn judge(&mut self) {
        if self.off {
            return;
        }
        let answers: VecDeque<Asked> = (0..12)
            .map(|_| match self.rng.below(8) {
                0 => Asked::Failed,
                1 => Asked::Said(r#"{"asks":"nothing","sure":1}"#.into()),
                2 => Asked::Said("garbage".into()),
                3 => Asked::Said(r#"{"asks":"pay","sure":1,"amount":"9.00","day":"Friday"}"#.into()),
                4 => Asked::Said(r#"{"asks":"meet","sure":1}"#.into()),
                _ => Asked::Said(r#"{"asks":"reply","sure":1}"#.into()),
            })
            .collect();
        judge::turn_for(&self.mem, self.run, self.generation, &self.conn, self.now, self.courier.swept());
        judge::work_for(&self.mem, self.run, &Ports4 { answers: Mutex::new(answers) });
        judge::turn_for(&self.mem, self.run, self.generation, &self.conn, self.now, self.courier.swept());
    }

    fn showing(&self) -> Vec<(String, String)> {
        // (notification id, notice id)
        self.store.list().into_iter().filter(|n| !n.dismissed).filter_map(|n| n.notice.map(|c| (n.id, c.notice_id))).filter(|(_, id)| mail_notice::is_mail_card(id)).collect()
    }

    fn press(&mut self) {
        let cards: Vec<String> = self.showing().into_iter().map(|(_, id)| id).filter(|id| id.starts_with(MAIL_CARD)).collect();
        if cards.is_empty() {
            return;
        }
        let id = &cards[self.rng.below(cards.len() as u64) as usize];
        let how = if self.rng.below(2) == 0 { Pressed::Opened } else { Pressed::NotNow };
        if let Some(thread) = judge::thread_of(&id[MAIL_CARD.len()..]) {
            judge::pressed(&self.conn, &thread, how, self.now);
        }
    }

    fn sweep(&mut self) {
        let all = self.showing();
        if all.is_empty() {
            return;
        }
        let (n, _) = &all[self.rng.below(all.len() as u64) as usize];
        self.store.dismiss(n);
    }

    fn put_away(&mut self) {
        let ids: Vec<i64> = self.conn.prepare("SELECT id FROM agenda WHERE source = 'mail' AND is_open = 1").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        if ids.is_empty() {
            return;
        }
        let id = ids[self.rng.below(ids.len() as u64) as usize];
        match self.rng.below(3) {
            0 => drop(store::dismiss(&self.conn, id, DAY * 2.0, self.now)),
            1 => drop(store::snooze(&self.conn, id, self.now + DAY, self.now)),
            _ => drop(store::done(&self.conn, id, self.now)),
        }
    }

    fn restart(&mut self) {
        // Settled first, so that what a restart changes can be told from what time does.
        let settled = self.up && !self.off && !self.disk_bad;
        if settled {
            for _ in 0..3 {
                self.tick();
            }
        }
        let before = self.store.mail_ids();
        // The shell: its memory, and what it knows of the service. Its process counter starts from nothing again;
        // the switch's own generation is in its state file and stays. Sometimes the service too.
        self.run = 0;
        self.mem = Memory::new();
        self.courier = Courier::new();
        self.mirror = Mirror::default();
        let service = self.rng.below(2) == 0;
        if service {
            // The service reads what it had written; what it could not write is gone.
            self.store = Store::open(self.path.clone());
            self.late.clear();
        }
        if settled && !service {
            for _ in 0..3 {
                self.tick();
            }
            let mut after = self.store.mail_ids();
            after.sort();
            let mut before = before;
            before.sort();
            assert_eq!(after, before, "a restart of the shell changed which cards show: ids must stay");
        }
    }

    fn switch_off(&mut self) {
        if self.off {
            return;
        }
        self.off = true;
        self.run += 1;
        self.generation += 1;
        self.mem.forget(self.run);
        self.late.clear();
        judge::clear(&self.conn);
        let _ = yantrik_companion::mail_sense::remove_unseen(&self.conn);
        self.courier.forget();
    }

    fn switch_on(&mut self) {
        self.off = false;
    }

    fn clock_ms(&self) -> u64 {
        (self.now * 1000.0) as u64
    }

    /// One send, as the shell makes it: the whole set, with the next order number. It may be lost (the service is
    /// down), held back and delivered late (a set arrives late, after newer ones), or fail to be saved.
    fn send(&mut self, w: &judge::Wanted) {
        let order = self.courier.order(self.generation, self.clock_ms());
        let params = judge::sync::params(w, order);
        if !self.up {
            self.courier.answered(w, &Err("down".to_string()));
            return;
        }
        if self.rng.below(12) == 0 {
            // Held back on the way: the shell hears nothing, and sends again at the next turn.
            self.late.push(params);
            self.courier.answered(w, &Err("timed out".to_string()));
            return;
        }
        let before = self.store.mail_ids();
        let answer = Ok(announce(&self.store, &Ready::parse(&params).unwrap(), Local::now()));
        self.note_interrupts(&before, w);
        self.courier.answered(w, &answer);
    }

    /// A mail asks to interrupt once, ever: no mail's key is on two cards that were granted an interrupt.
    fn note_interrupts(&mut self, before: &[String], w: &judge::Wanted) {
        for n in self.store.list() {
            let Some(c) = n.notice else { continue };
            if before.contains(&c.notice_id) || !mail_notice::is_mail_card(&c.notice_id) {
                continue;
            }
            if c.attention == yantrik_ipc_contracts::notifications::notice::Attention::Interrupt {
                let key = w.cards.iter().find(|k| k.id() == c.notice_id).map(|k| k.mail.clone()).expect("an interrupt is a card of the set");
                assert!(self.interrupted.insert(key), "a mail asked to interrupt twice");
            }
        }
    }

    /// A set held back on the way reaches the service now, older than what it has taken: it is refused.
    fn deliver_late(&mut self) {
        if !self.up || self.late.is_empty() || self.rng.below(3) != 0 {
            return;
        }
        let i = self.rng.below(self.late.len() as u64) as usize;
        let params = self.late.remove(i);
        let held = self.store.mail_ids();
        let answer = announce(&self.store, &Ready::parse(&params).unwrap(), Local::now());
        if answer["refused"] == "older" {
            assert_eq!(self.store.mail_ids(), held, "a refused set changed what shows");
        }
    }

    /// The desktop polls about once a second.
    fn poll(&mut self) {
        if self.up {
            self.mirror.poll(&self.store);
        }
    }

    /// A read of the agenda fails: nothing may be sent, and what shows must not change (an error is not an empty answer).
    fn agenda(&mut self, bad: bool) {
        if bad == self.db_bad {
            return;
        }
        self.db_bad = bad;
        if bad {
            self.conn.execute_batch("ALTER TABLE mail_told RENAME TO mail_told_away; CREATE TABLE mail_told (x INTEGER)").unwrap();
        } else {
            self.conn.execute_batch("DROP TABLE mail_told; ALTER TABLE mail_told_away RENAME TO mail_told").unwrap();
        }
    }

    fn disk(&mut self, bad: bool) {
        if bad == self.disk_bad {
            return;
        }
        self.disk_bad = bad;
        for file in [self.path.clone(), self.path.with_extension("notices.json")] {
            let temp = file.with_extension(format!("tmp{}", std::process::id()));
            if bad {
                let _ = std::fs::create_dir_all(&temp);
            } else {
                let _ = std::fs::remove_dir(&temp);
            }
        }
    }

    /// What the shell does at each Think arm: say what should show, if it differs from what the service
    /// confirmed. Off is the empty set, sent once after every start and after every Off.
    fn tick(&mut self) {
        self.deliver_late();
        if self.off {
            let empty = judge::Wanted::default();
            if self.courier.due(&empty) {
                self.send(&empty);
                if !self.courier.due(&empty) {
                    self.owed.settle();
                }
            }
            self.poll();
            return;
        }
        let Some(w) = judge::turn_for(&self.mem, self.run, self.generation, &self.conn, self.now, self.courier.swept()) else { return };
        if self.courier.due(&w) && (w.cards.is_empty() && w.more.is_none() || self.owed.mark()) {
            self.send(&w);
        }
        self.poll();
    }

    /// Settled: the service is up and has been told. Then the invariants hold.
    fn check(&mut self, step: usize, what: &str) {
        if !self.up {
            return;
        }
        self.disk(false);
        self.agenda(false);
        for _ in 0..3 {
            self.tick();
        }
        let mut held = self.store.mail_ids();
        held.sort();
        // What the desktop draws is what the service holds: the mirror of every poll, the removals included.
        self.mirror.poll(&self.store);
        let mut shown: Vec<String> = self.showing().into_iter().map(|(_, id)| id).collect();
        shown.sort();
        assert_eq!(self.mirror.mail_ids(), shown, "step {step} ({what}): the desktop's mirror draws what the service no longer shows");
        if self.off {
            assert!(held.is_empty(), "step {step} ({what}): Off, and cards of mail are showing: {held:?}");
            return;
        }
        let want = judge::wanted(&self.conn, self.now, &judge::Ask { generation: self.generation, no_model: false, swept: self.courier.swept() }).unwrap();
        assert_eq!(held, want.ids(), "step {step} ({what}): what shows is not what is wanted");
        // Every mail judged to matter, not dealt with and not put away, is on a card or in the count.
        for r in told::rows(&self.conn, self.now).unwrap().iter().filter(|r| !r.dealt && !r.hidden && self.now - r.at as f64 <= 3.0 * DAY) {
            let key = judge::card_key(&r.thread);
            let on_card = want.cards.iter().any(|c| c.thread == key);
            assert!(on_card || want.more.is_some(), "step {step} ({what}): a mail that matters is on no card and in no count: {r:?}");
        }
        self.exact(step, what, &want);
        // A mind reads that cards exist, and nothing they say.
        let text = serde_json::to_string(&self.store.list_for(false)).unwrap();
        for c in &want.cards {
            assert!(!text.contains(&c.thread), "step {step} ({what}): a thread key reached a mind");
        }
        assert!(!text.contains("asks you something") && !text.contains("Open Email to see"), "step {step} ({what}): words of a card reached a mind");
    }
}

impl World {
    /// The exact set of cards with their words, the summary's number and the limits, worked out here from the
    /// agenda's rows by a plainer rule than `plan`.
    fn exact(&self, step: usize, what: &str, want: &judge::Wanted) {
        let rows = told::rows(&self.conn, self.now).expect("the agenda can be read");
        let mut by_thread: std::collections::BTreeMap<String, Vec<&told::Row>> = Default::default();
        // Mail is news for three days, and no longer.
        for r in rows.iter().filter(|r| !r.dealt && !r.hidden && self.now - r.at as f64 <= 3.0 * DAY) {
            by_thread.entry(r.thread.clone()).or_default().push(r);
        }
        let mut carded_asks = 0usize;
        for c in &want.cards {
            let (thread, news) = by_thread.iter().find(|(t, _)| judge::card_key(t) == c.thread).unwrap_or_else(|| panic!("step {step} ({what}): a card for a thread with nothing undealt"));
            let asks: Vec<&&told::Row> = news.iter().filter(|r| !r.plain).collect();
            let newest = asks.iter().max_by_key(|r| (r.at, r.identity.clone())).expect("a card stands for a mail that asks");
            assert_eq!(c.title, newest.title, "step {step} ({what}): the card does not say the newest mail ({thread})");
            assert!(c.why.starts_with(&newest.why), "step {step} ({what}): the card does not say the newest mail's words");
            let more = asks.len() - 1;
            assert_eq!(c.why.contains("more mail"), more > 0, "step {step} ({what}): 'and more' is wrong");
            carded_asks += asks.len();
        }
        // The limits, by the day the newest mail came.
        let mut per: std::collections::BTreeMap<(String, bool), usize> = Default::default();
        for c in &want.cards {
            let (_, news) = by_thread.iter().find(|(t, _)| judge::card_key(t) == c.thread).unwrap();
            let newest = news.iter().filter(|r| !r.plain).max_by_key(|r| (r.at, r.identity.clone())).unwrap();
            *per.entry((judge::day_of(newest.at as f64).0, newest.known)).or_default() += 1;
        }
        for ((day, known), n) in per {
            assert!(n <= if known { judge::CAP_KNOWN } else { judge::CAP_OTHER }, "step {step} ({what}): {n} cards on {day} (known: {known}), over the limit");
        }
        let swept = self.courier.swept();
        let open = want.cards.iter().filter(|c| !swept.contains(&c.id())).count();
        assert!(open <= judge::MAX_CARDS, "step {step} ({what}): more than {} cards that are not swept away", judge::MAX_CARDS);
        // The summary's number: every undealt mail that is not on a card.
        let left = by_thread.values().map(|v| v.len()).sum::<usize>() - carded_asks;
        let said: usize = want.more.as_ref().map_or(0, |m| {
            let n = |t: &str| t.split_whitespace().next().and_then(|w| w.parse::<usize>().ok());
            if m.title.contains(" more mail") { n(&m.title).unwrap_or(0) } else { 0 }
        });
        if left > 0 {
            assert_eq!(said, left, "step {step} ({what}): the summary counts {said} mails, {left} are on no card");
        }
    }
}

fn walk(seed: u64, steps: usize) {
    let mut w = World::new(seed);
    for step in 0..steps {
        let what = match w.rng.below(25) {
            0..=4 => {
                w.mail_comes();
                "mail comes"
            }
            5..=8 => {
                w.judge();
                "judged"
            }
            9 => {
                w.press();
                "pressed"
            }
            10 => {
                w.sweep();
                "swept away"
            }
            11 => {
                w.put_away();
                "put away"
            }
            12 => {
                // The call is lost: nothing is told this tick.
                "call lost"
            }
            13 => {
                w.up = !w.up;
                "service up or down"
            }
            14 => {
                w.restart();
                "restart"
            }
            15 => {
                w.now += DAY * (1 + w.rng.below(2)) as f64;
                "midnight"
            }
            16 => {
                w.now -= DAY;
                "clock back"
            }
            17 => {
                if w.rng.below(3) == 0 {
                    w.switch_off();
                    "off"
                } else {
                    w.now += 60.0;
                    "time passes"
                }
            }
            18 => {
                w.switch_on();
                "on"
            }
            19 => {
                let bad = w.rng.below(2) == 0;
                w.disk(bad);
                "the disk fails or heals"
            }
            20 => {
                // The agenda cannot be read for a few turns: nothing is sent, and nothing that shows changes.
                let before = w.store.mail_ids();
                let held_back = std::mem::take(&mut w.late);
                w.agenda(true);
                for _ in 0..3 {
                    w.tick();
                }
                assert_eq!(w.store.mail_ids(), before, "step {step}: an error of the database was read as an empty answer");
                w.agenda(false);
                w.late = held_back;
                "the agenda cannot be read"
            }
            _ => {
                w.now += 300.0;
                "time passes"
            }
        };
        if what != "call lost" {
            w.tick();
        }
        if step % 3 == 0 || what == "off" || what == "on" {
            w.check(step, what);
        }
        // The clock only goes back for one step.
        if what == "clock back" {
            w.now += DAY;
        }
    }
    // Everything ends well: the service is up, the switch on, and one more tick settles it.
    w.up = true;
    w.switch_on();
    w.check(steps, "the end");
    w.switch_off();
    w.check(steps + 1, "the end, off");
}

#[test]
fn the_random_walk_over_the_real_agenda_and_the_real_store_keeps_every_promise() {
    walk(0x5eed_1828, 3000);
}

#[test]
fn another_walk_with_another_seed() {
    walk(0xfeed_beef, 3000);
}
