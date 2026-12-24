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
    now: f64,
    up: bool,
    off: bool,
    next_mail: u64,
    rng: Rng,
    /// The desktop's mirror of the service, kept as the shell keeps it: what each poll says, applied.
    mirror: Mirror,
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
        for incoming in since.changed {
            match self.items.iter().position(|e| e.id == incoming.id) {
                Some(i) => self.items[i] = incoming,
                None => self.items.push(incoming),
            }
        }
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
        World { conn, store: Store::open(path.clone()), path, mem: Memory::new(), courier: Courier::new(), owed, run: 100, now: noon(), up: true, off: false, next_mail: 0, rng: Rng(seed), mirror: Mirror::default() }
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
        judge::turn_for(&self.mem, self.run, &self.conn, self.now);
        judge::work_for(&self.mem, self.run, &Ports4 { answers: Mutex::new(answers) });
        judge::turn_for(&self.mem, self.run, &self.conn, self.now);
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
        // The shell: its memory, and what it knows of the service. Sometimes the service too.
        self.run += 0;
        self.mem = Memory::new();
        self.courier = Courier::new();
        self.mirror = Mirror::default();
        if self.rng.below(2) == 0 {
            self.store = Store::open(self.path.clone());
        }
    }

    fn switch_off(&mut self) {
        if self.off {
            return;
        }
        self.off = true;
        self.run += 1;
        self.mem.forget(self.run);
        judge::clear(&self.conn);
        let _ = yantrik_companion::mail_sense::remove_unseen(&self.conn);
        self.courier.forget();
    }

    fn switch_on(&mut self) {
        self.off = false;
    }

    /// What the shell does at each Think arm: say what should show, if it differs from what the service
    /// confirmed, and Off is the empty set while it is owed.
    fn tick(&mut self) {
        if self.off {
            if self.owed.is_owed() && self.up {
                let empty = judge::Wanted::default();
                let answer = Ok(announce(&self.store, &Ready::parse(&judge::sync::params(&empty)).unwrap(), Local::now()));
                if self.courier.answered(&empty, &answer) {
                    self.owed.settle();
                }
            }
            return;
        }
        let Some(w) = judge::turn_for(&self.mem, self.run, &self.conn, self.now) else { return };
        if !self.courier.due(&w) {
            return;
        }
        if !w.cards.is_empty() || w.more.is_some() {
            if !self.owed.mark() {
                return;
            }
        }
        let answer = if self.up { Ok(announce(&self.store, &Ready::parse(&judge::sync::params(&w)).unwrap(), Local::now())) } else { Err("down".to_string()) };
        self.courier.answered(&w, &answer);
    }

    /// Settled: the service is up and has been told. Then the invariants hold.
    fn check(&mut self, step: usize, what: &str) {
        if !self.up {
            return;
        }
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
        let want = judge::wanted(&self.conn, self.now, self.run, false);
        assert_eq!(held, want.ids(), "step {step} ({what}): what shows is not what is wanted");
        // Every mail judged to matter, not dealt with and not put away, is on a card or in the count.
        for r in told::rows(&self.conn, self.now).iter().filter(|r| !r.dealt && !r.hidden) {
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
        let rows = told::rows(&self.conn, self.now);
        let mut by_thread: std::collections::BTreeMap<String, Vec<&told::Row>> = Default::default();
        for r in rows.iter().filter(|r| !r.dealt && !r.hidden) {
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
        assert!(want.cards.len() <= judge::MAX_CARDS, "step {step} ({what}): more than {} cards", judge::MAX_CARDS);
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
        let what = match w.rng.below(22) {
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
