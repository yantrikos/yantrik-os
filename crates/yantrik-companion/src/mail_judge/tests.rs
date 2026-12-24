//! The loop over a fake clock, fake ports and a real in-memory database. No model, no mail server.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use yantrik_brain::agenda::{store, State, Switches};
use yantrik_brain::ingest::{take, Authenticated, Labels, Privacy, Sender, Signal};

use super::*;

const RUN: u64 = 5;
const MARK: &str = "ZZMARKERZZ";
const ON: Switches = Switches { private: false, enabled: true };
const NS: &str = "mail/acct";
/// Midday of some day, so that "the same day" and "after midnight" are both a few hours away.
fn noon() -> f64 {
    let (_, start) = day_of(1_800_000_000.0);
    start + 12.0 * 3600.0
}

fn db() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    yantrik_brain::ingest::migrate(&c).unwrap();
    c
}

fn sig(identity: &str, group: &str, sender: Sender) -> Signal {
    Signal {
        namespace: NS.into(),
        identity: identity.into(),
        kind: "mail.new".into(),
        at: noon() as i64 - 600,
        group_key: group.into(),
        labels: Labels::outside("mail", Privacy::Private, sender, Authenticated::Pass, false),
        needs_review: false,
    }
}

fn put(c: &Connection, signals: Vec<Signal>) {
    for chunk in signals.chunks(40) {
        take(c, noon(), ON, chunk).unwrap();
    }
}

// ---- fake ports ------------------------------------------------------------------------------------

enum Text {
    Mail { subject: String, body: String, cut: bool },
    Gone,
    Disabled,
    Failed,
}
enum Ans {
    Said(String),
    Failed,
    NoModel,
}

/// A script per identity: what `text` gives, one per call, the last one for every call after.
struct Fake {
    /// `may` answers true this many times, then false. `usize::MAX`: always.
    may_for: AtomicUsize,
    model: bool,
    texts: Mutex<HashMap<String, VecDeque<Text>>>,
    default_text: Mutex<Option<(String, String, bool)>>,
    answers: Mutex<VecDeque<Ans>>,
    default_answer: Mutex<String>,
    texts_read: AtomicUsize,
    asked: Mutex<Vec<String>>,
    on_ask: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// `late` answers true once this many texts were read: `usize::MAX`, never.
    late_after: AtomicUsize,
    /// The identity whose reading panics, with the mail's text in the message.
    panic_on: Mutex<Option<String>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            may_for: AtomicUsize::new(usize::MAX),
            model: true,
            texts: Mutex::default(),
            default_text: Mutex::new(Some(("Subject".into(), "Could you send me the plan?".into(), false))),
            answers: Mutex::default(),
            default_answer: Mutex::new(r#"{"asks":"reply","sure":1}"#.into()),
            texts_read: AtomicUsize::new(0),
            asked: Mutex::default(),
            on_ask: Mutex::new(None),
            late_after: AtomicUsize::new(usize::MAX),
            panic_on: Mutex::new(None),
        }
    }
    fn says(self, a: &str) -> Fake {
        *self.default_answer.lock().unwrap() = a.into();
        self
    }
    fn script(&self, identity: &str, texts: Vec<Text>) {
        self.texts.lock().unwrap().insert(identity.into(), texts.into());
    }
    fn answers(&self, a: Vec<Ans>) {
        *self.answers.lock().unwrap() = a.into();
    }
    fn reads(&self) -> usize {
        self.texts_read.load(Ordering::SeqCst)
    }
    fn questions(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

impl Ports for Fake {
    fn may(&self) -> bool {
        let left = self.may_for.load(Ordering::SeqCst);
        if left == usize::MAX {
            return true;
        }
        if left == 0 {
            return false;
        }
        self.may_for.store(left - 1, Ordering::SeqCst);
        true
    }
    fn model(&self) -> bool {
        self.model
    }
    fn late(&self, _started: std::time::Instant) -> bool {
        self.texts_read.load(Ordering::SeqCst) >= self.late_after.load(Ordering::SeqCst)
    }
    fn text(&self, identity: &str) -> Read {
        self.texts_read.fetch_add(1, Ordering::SeqCst);
        if self.panic_on.lock().unwrap().as_deref() == Some(identity) {
            panic!("slice of {MARK} at byte 5");
        }
        let mut all = self.texts.lock().unwrap();
        let next = all.get_mut(identity).and_then(|q| if q.len() > 1 { q.pop_front() } else { q.front().map(copy_text) });
        match next {
            Some(Text::Mail { subject, body, cut }) => Read::Text { subject, body, cut },
            Some(Text::Gone) => Read::Gone,
            Some(Text::Disabled) => Read::Disabled,
            Some(Text::Failed) => Read::Failed,
            None => match self.default_text.lock().unwrap().clone() {
                Some((subject, body, cut)) => Read::Text { subject, body, cut },
                None => Read::Failed,
            },
        }
    }
    fn ask(&self, question: &str) -> Asked {
        self.asked.lock().unwrap().push(question.to_string());
        if let Some(f) = self.on_ask.lock().unwrap().as_ref() {
            f();
        }
        match self.answers.lock().unwrap().pop_front() {
            Some(Ans::Said(s)) => Asked::Said(s),
            Some(Ans::Failed) => Asked::Failed,
            Some(Ans::NoModel) => Asked::NoModel,
            None => Asked::Said(self.default_answer.lock().unwrap().clone()),
        }
    }
}

fn copy_text(t: &Text) -> Text {
    match t {
        Text::Mail { subject, body, cut } => Text::Mail { subject: subject.clone(), body: body.clone(), cut: *cut },
        Text::Gone => Text::Gone,
        Text::Disabled => Text::Disabled,
        Text::Failed => Text::Failed,
    }
}

fn turn(mem: &Memory, c: &Connection, now: f64) -> Vec<Told> {
    turn_for(mem, RUN, c, now)
}
fn pass(mem: &Memory, p: &Fake) {
    work_for(mem, RUN, p)
}
/// One full round: the worker lists, the clock reads, the worker writes.
/// What is told is posted, as a courier that finds the service up does (see `round2` for the rest).
fn round(mem: &Memory, c: &Connection, p: &Fake, now: f64) -> Vec<Told> {
    let mut told = turn(mem, c, now);
    pass(mem, p);
    told.extend(turn(mem, c, now));
    for t in &told {
        delivered_for(mem, c, t.id(), Delivery::Stored);
    }
    told
}

fn entry(c: &Connection, group: &str) -> store::Entry {
    store::find(c, "mail", &yantrik_brain::ingest::mail::source_id(NS, group)).unwrap().unwrap()
}

fn cards(told: &[Told]) -> Vec<&Told> {
    told.iter().filter(|t| matches!(t, Told::Card { .. })).collect()
}

// ---- the model that may read ----------------------------------------------------------------------

fn cand(name: &str, local: bool, forwards: bool) -> model::Candidate {
    model::Candidate { name: name.into(), account_local: local, forwards_elsewhere: forwards }
}

#[test]
fn only_a_model_at_home_may_read_mail() {
    let (home, cloud, forwarding) = (cand("ollama/qwen3:27b", true, false), cand("openai/gpt", false, false), cand("ollama/glm:cloud", true, true));
    assert_eq!(model::reader(None, Some(&home)).as_deref(), Some("ollama/qwen3:27b"), "the companion's pick, at home");
    assert_eq!(model::reader(Some(&home), Some(&cloud)).as_deref(), Some("ollama/qwen3:27b"), "the private lane first");
    assert_eq!(model::reader(None, Some(&cloud)), None, "an account that is not local");
    assert_eq!(model::reader(None, Some(&forwarding)), None, "a local address that forwards elsewhere");
    assert_eq!(model::reader(Some(&forwarding), Some(&home)), None, "a lane that is set and not at home is not passed over for another");
    assert_eq!(model::reader(Some(&cloud), Some(&home)), None);
    assert_eq!(model::reader(None, None), None);
    assert_eq!(model::reader(None, Some(&cand("", true, false))), None);
    assert_eq!(model::reader(None, Some(&cand("no-account-part", true, false))), None, "the gateway is asked for <account>/<model>");
}

// ---- the reading ------------------------------------------------------------------------------------

#[test]
fn a_mail_that_asks_is_read_judged_and_told_once() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    let told = round(&mem, &c, &p, noon());
    assert_eq!(told.len(), 1, "{told:?}");
    let Told::Card { title, why, interrupt, entry: id, thread, n, .. } = &told[0] else { panic!("{told:?}") };
    assert_eq!((title.as_str(), why.as_str(), *interrupt), ("Someone you write to asks you something", "It asks you a question.", true));
    assert_eq!(entry(&c, "g1").id, *id);
    assert_eq!(thread, &card_key(&entry(&c, "g1").source_id));
    assert_eq!((*n, told[0].id()), (1, format!("mail:{thread}-1").as_str()));
    assert_eq!((entry(&c, "g1").state, entry(&c, "g1").title_public), (State::WaitingPerson, false));
    assert_eq!((p.reads(), p.questions()), (1, 1));
    // Nothing is read twice.
    assert!(round(&mem, &c, &p, noon() + 1.0).is_empty());
    assert_eq!((p.reads(), p.questions()), (1, 1));
}

#[test]
fn what_needs_no_reading_is_settled_before_any_is_read() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut list = sig("list", "g1", Sender::Stranger);
    list.labels.list = true;
    let mut odd = sig("odd", "g2", Sender::Stranger);
    odd.needs_review = true;
    put(&c, vec![list, odd]);
    let told = turn(&mem, &c, noon());
    assert_eq!(entry(&c, "g1").state, State::Dropped, "a mailing list is let go");
    assert_eq!(told.iter().filter(|t| matches!(t, Told::More { .. })).count(), 1, "one summary: a mail to be placed by hand, and one let go");
    assert_eq!(mem.held(), (0, 0), "nothing is listed to read");
    pass(&mem, &p);
    assert_eq!(p.reads(), 0);
}

#[test]
fn a_mail_the_person_dealt_with_elsewhere_is_let_go_in_silence() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.script("a", vec![Text::Gone]);
    let told = round(&mem, &c, &p, noon());
    assert_eq!(entry(&c, "g1").state, State::Dropped);
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some(yantrik_brain::judge::GONE));
    assert_eq!(p.questions(), 0, "nothing was asked of a model");
    assert!(cards(&told).is_empty());
    assert!(matches!(told.as_slice(), [Told::More { title, .. }] if title == "1 mail let go in silence today"), "{told:?}");
}

#[test]
fn a_mail_read_in_part_is_never_let_go_in_silence() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new().says(r#"{"asks":"nothing","sure":1}"#));
    p.script("a", vec![Text::Mail { subject: "Hello".into(), body: "Just hello.".into(), cut: true }]);
    put(&c, vec![sig("a", "g1", Sender::Stranger), sig("b", "g2", Sender::Stranger)]);
    round(&mem, &c, &p, noon());
    assert_eq!(entry(&c, "g1").state, State::WaitingPerson);
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some("I could not read all of it."));
    assert_eq!(entry(&c, "g2").state, State::Dropped, "the same mail whole, and nothing asked, is let go");
}

#[test]
fn the_adapter_off_or_may_false_stops_the_pass_and_keeps_nothing_of_it() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    turn(&mem, &c, noon());
    // Disabled on the second mail: the first, judged in this pass, is kept no more than the second.
    p.script("b", vec![Text::Disabled]);
    pass(&mem, &p);
    assert_eq!(mem.held(), (2, 0), "listed, nothing kept");
    assert_eq!(p.questions(), 1);
    // `may` false in each gap: before the text, after it, after the answer.
    for (gap, reads, asks) in [(0, 0, 0), (1, 1, 0), (2, 1, 1)] {
        let q = Fake::new();
        q.may_for.store(gap, Ordering::SeqCst);
        let before = (q.reads(), q.questions());
        pass(&mem, &q);
        assert_eq!((q.reads() - before.0, q.questions() - before.1), (reads, asks), "gap {gap}");
        assert_eq!(mem.held(), (2, 0), "gap {gap}: nothing kept");
    }
    // And with `may` true again it goes on, as if nothing had happened.
    pass(&mem, &Fake::new());
    assert_eq!(mem.held(), (2, 2));
}

#[test]
fn the_server_failing_is_asked_again_at_most_five_passes_and_then_the_mail_is_not_read() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.script("a", vec![Text::Failed]);
    turn(&mem, &c, noon());
    for n in 1..SERVER_PASSES {
        pass(&mem, &p);
        assert_eq!((p.reads(), mem.held()), (n as usize, (1, 0)), "pass {n}: again at the next");
    }
    pass(&mem, &p);
    assert_eq!((p.reads(), mem.held()), (SERVER_PASSES as usize, (1, 1)));
    assert_eq!(p.questions(), 0);
    let told = turn(&mem, &c, noon());
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some("No AI you allow for your mail read it."));
    assert!(told.iter().all(|t| matches!(t, Told::More { .. })), "a plain notice is in the summary, not a card: {told:?}");
}

#[test]
fn a_model_that_failed_or_was_unusable_is_asked_again_and_a_missing_model_leaves_the_mail_unjudged() {
    for first in [Ans::Failed, Ans::Said("I think it asks something".into())] {
        let c = db();
        let (mem, p) = (Memory::new(), Fake::new());
        put(&c, vec![sig("a", "g1", Sender::Known)]);
        p.answers(vec![first, Ans::Said(r#"{"asks":"reply","sure":1}"#.into())]);
        round(&mem, &c, &p, noon());
        assert_eq!(entry(&c, "g1").state, State::WaitingModel, "not told yet: it is asked again at the next pass");
        round(&mem, &c, &p, noon() + 1.0);
        assert_eq!((p.questions(), entry(&c, "g1").title.as_str()), (2, "Someone you write to asks you something"), "the second try answers");
    }
    // An answer that makes no sense twice is the end of it: once, and once more.
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers(vec![Ans::Said("x".into()), Ans::Said("{}".into())]);
    let mut told = round(&mem, &c, &p, noon());
    told.extend(round(&mem, &c, &p, noon() + 1.0));
    told.extend(round(&mem, &c, &p, noon() + 2.0));
    assert_eq!(p.questions(), 2, "once, and once more");
    assert_eq!(store::reason_of(&c, entry(&c, "g1").id).as_deref(), Some("No AI you allow for your mail read it."));
    assert!(cards(&told).is_empty());
    // A model that fails leaves the mail waiting (see round2 for the day it is given).
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers(vec![Ans::Failed, Ans::Failed, Ans::Failed]);
    for k in 0..3 {
        round(&mem, &c, &p, noon() + k as f64);
    }
    assert_eq!((p.questions(), entry(&c, "g1").state), (3, State::WaitingModel), "asked at every pass, and still waiting");
    // No model at home: the mail is not even fetched, and stays unjudged.
    let c = db();
    let (mem, mut p) = (Memory::new(), Fake::new());
    p.model = false;
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    round(&mem, &c, &p, noon());
    assert_eq!((p.reads(), p.questions()), (0, 0));
    assert_eq!(entry(&c, "g1").state, State::WaitingModel, "so that it is judged when a model is there");
    // The same when the allowed model goes between the check and the question.
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    p.answers(vec![Ans::NoModel]);
    round(&mem, &c, &p, noon());
    assert_eq!((p.reads(), p.questions()), (1, 1));
    assert_eq!(entry(&c, "g1").state, State::WaitingModel);
}

#[test]
fn twenty_are_held_ten_are_read_in_a_pass_and_the_newest_come_first() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let mut signals: Vec<Signal> = (0..30).map(|i| sig(&format!("m{i:02}"), &format!("g{i:02}"), Sender::Known)).collect();
    for (i, s) in signals.iter_mut().enumerate() {
        s.at = noon() as i64 - 1000 + i as i64; // m00 is the oldest, m29 the newest
    }
    put(&c, signals);
    turn(&mem, &c, noon());
    assert_eq!(mem.held(), (HELD, 0));
    pass(&mem, &p);
    assert_eq!((p.reads(), mem.held()), (PER_PASS, (HELD, PER_PASS)));
    let told = turn(&mem, &c, noon());
    assert_eq!(cards(&told).len(), 8, "the first ten, newest first, are judged; the known are allowed 8 cards");
    assert!(matches!(told.last(), Some(Told::More { title, .. }) if title == "2 more mails"), "{told:?}");
    for i in (30 - PER_PASS)..30 {
        assert_eq!(entry(&c, &format!("g{i:02}")).state, State::WaitingPerson, "g{i:02}");
    }
    assert_eq!(entry(&c, "g19").state, State::WaitingModel);
    assert_eq!(mem.held().0, HELD, "refilled with the next");
}

// ---- one run, and a switch that goes off ------------------------------------------------------------

#[test]
fn a_late_answer_of_an_old_run_writes_nothing_and_what_was_held_is_dropped() {
    let c = db();
    let mem = Arc::new(Memory::new());
    let p = Fake::new();
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    turn(&mem, &c, noon());
    // The switch goes off while the model is thinking.
    let m = mem.clone();
    *p.on_ask.lock().unwrap() = Some(Box::new(move || m.forget(RUN + 1)));
    pass(&mem, &p);
    assert_eq!(mem.held(), (0, 0), "dropped, and the answer of the old run was not kept");
    assert!(turn(&mem, &c, noon()).is_empty(), "the old run writes nothing either");
    assert_eq!(entry(&c, "g1").state, State::WaitingModel, "nothing was written");
    // The new run begins from the database, as after a restart.
    *p.on_ask.lock().unwrap() = None;
    let told = turn_for(&mem, RUN + 1, &c, noon());
    assert!(told.is_empty());
    assert_eq!(mem.held().0, 2);
    work_for(&mem, RUN + 1, &p);
    assert_eq!(turn_for(&mem, RUN + 1, &c, noon()).len(), 2);
}

#[test]
fn the_shells_memory_goes_with_the_run_when_the_switch_goes_off() {
    let c = db();
    put(&c, vec![sig("a", "g1", Sender::Known)]);
    // Other tests end the shared run now and then; what is asked is that it is gone after an end.
    for _ in 0..20 {
        super::turn(&c, noon());
        if MEMORY.held().0 == 1 {
            break;
        }
    }
    crate::mail_sense::forget();
    assert_eq!(MEMORY.held(), (0, 0));
}

#[test]
fn a_restart_loses_only_what_was_in_memory() {
    let c = db();
    let p = Fake::new();
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    let first = Memory::new();
    let mut posted = turn(&first, &c, noon());
    pass(&first, &p);
    posted.extend(turn(&first, &c, noon()));
    for t in &posted {
        delivered_for(&first, &c, t.id(), Delivery::Stored);
    }
    assert_eq!((entry(&c, "g1").state, entry(&c, "g2").state), (State::WaitingPerson, State::WaitingPerson));
    put(&c, vec![sig("c", "g3", Sender::Known)]);
    turn(&first, &c, noon());
    // Restart: a new memory and the same file. The one not yet read is listed again; the two told are not told again.
    let second = Memory::new();
    let told = round(&second, &c, &p, noon() + 5.0);
    assert_eq!(cards(&told).len(), 1, "{told:?}");
    assert_eq!(p.reads(), 3, "each mail read once");
}

// ---- the limits -------------------------------------------------------------------------------------

#[test]
fn eight_cards_a_day_from_people_the_person_writes_to_and_the_rest_in_one_card() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..10).map(|i| sig(&format!("m{i}"), &format!("g{i}"), Sender::Known)).collect());
    let told = round(&mem, &c, &p, noon());
    assert_eq!(cards(&told).len(), CAP_KNOWN as usize, "{told:?}");
    let more: Vec<_> = told.iter().filter_map(|t| if let Told::More { title, .. } = t { Some(title.as_str()) } else { None }).collect();
    assert_eq!(more, ["2 more mails"], "over the limit is not 'could not judge'");
    for i in 0..10 {
        assert_eq!(entry(&c, &format!("g{i}")).state, State::WaitingPerson, "the entry in For you is made whatever the card does");
    }
}

#[test]
fn a_flood_of_two_hundred_strangers_is_three_cards_and_one_summary() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, (0..200).map(|i| sig(&format!("m{i:03}"), &format!("g{i:03}"), Sender::Stranger)).collect());
    let mut all = Vec::new();
    for n in 0..60 {
        all.extend(round(&mem, &c, &p, noon() + n as f64));
    }
    assert_eq!(p.reads(), 200);
    assert_eq!(cards(&all).len(), CAP_OTHER as usize, "three cards");
    // The summary is updated in place: each version takes the place of the one before, and one stands.
    let mut standing: Vec<(String, String)> = Vec::new();
    for t in &all {
        if let Told::More { id, supersedes, title, .. } = t {
            if let Some(old) = supersedes {
                standing.retain(|(i, _)| i != old);
            }
            standing.push((id.clone(), title.clone()));
        }
    }
    assert_eq!(standing.len(), 1, "{standing:?}");
    assert_eq!(standing[0].1, "197 more mails");
    for i in 0..200 {
        assert_eq!(entry(&c, &format!("g{i:03}")).state, State::WaitingPerson);
    }
}

#[test]
fn the_summary_says_what_it_could_not_judge_and_what_was_let_go() {
    let c = db();
    // Four mails whose answer the model could not make sense of, twice: they could not be judged.
    let (mem, p) = (Memory::new(), Fake::new().says("I think this is about a pump"));
    put(&c, (0..4).map(|i| sig(&format!("m{i}"), &format!("g{i}"), Sender::Known)).collect());
    let mut told = round(&mem, &c, &p, noon());
    told.extend(round(&mem, &c, &p, noon() + 1.0));
    let told: Vec<Told> = told.into_iter().filter(|t| matches!(t, Told::More { title, .. } if title == "4 more mails I could not judge")).collect();
    assert_eq!(told.len(), 1, "a plain notice is never a card of its own: {told:?}");
    let Told::More { title, body, supersedes, .. } = &told[0] else { panic!() };
    assert_eq!((title.as_str(), supersedes), ("4 more mails I could not judge", &None));
    assert!(!body.contains("silence"));
    // Two newsletters later, the same card says so at its foot, in place.
    let q = Fake::new().says(r#"{"asks":"nothing","sure":1}"#);
    put(&c, vec![sig("n1", "gn1", Sender::Stranger), sig("n2", "gn2", Sender::Stranger)]);
    let told = round(&mem, &c, &q, noon() + 60.0);
    let Some(Told::More { title, body, supersedes, id }) = told.last() else { panic!("{told:?}") };
    assert_eq!(title, "4 more mails I could not judge");
    assert!(body.ends_with("2 mails let go in silence today."), "{body}");
    assert!(supersedes.is_some() && supersedes.as_ref() != Some(id));
    // Nothing changed: nothing is said again.
    assert!(round(&mem, &c, &q, noon() + 120.0).is_empty());
}

#[test]
fn what_was_let_go_is_told_alone_when_that_is_all_there_is() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new().says(r#"{"asks":"nothing","sure":1}"#));
    put(&c, vec![sig("n1", "g1", Sender::Stranger), sig("n2", "g2", Sender::Stranger)]);
    let told = round(&mem, &c, &p, noon());
    assert!(matches!(told.as_slice(), [Told::More { title, .. }] if title == "2 mails let go in silence today"), "{told:?}");
}

#[test]
fn the_limits_are_the_days_and_a_restart_and_midnight_are_both_seen() {
    let c = db();
    let p = Fake::new();
    let first = Memory::new();
    put(&c, (0..5).map(|i| sig(&format!("a{i}"), &format!("ga{i}"), Sender::Stranger)).collect());
    let told = round(&first, &c, &p, noon());
    assert_eq!(cards(&told).len(), 3);
    // A restart in the same day: the count is in the database, so three are not three more.
    let second = Memory::new();
    put(&c, (0..3).map(|i| sig(&format!("b{i}"), &format!("gb{i}"), Sender::Stranger)).collect());
    let told = round(&second, &c, &p, noon() + 600.0);
    assert!(cards(&told).is_empty(), "{told:?}");
    assert!(matches!(told.as_slice(), [Told::More { title, supersedes: Some(_), .. }] if title == "5 more mails"), "{told:?}");
    // After midnight the day is new: three cards again, and a summary of its own, not the old one's.
    let (_, start) = day_of(noon());
    let tomorrow = start + 86_400.0 + 3600.0;
    put(&c, (0..4).map(|i| sig(&format!("c{i}"), &format!("gc{i}"), Sender::Stranger)).collect());
    let told = round(&Memory::new(), &c, &p, tomorrow);
    assert_eq!(cards(&told).len(), 3, "{told:?}");
    let Some(Told::More { title, supersedes, .. }) = told.last() else { panic!("{told:?}") };
    assert_eq!((title.as_str(), supersedes), ("1 more mail", &None));
}

#[test]
fn two_mails_in_one_thread_are_one_entry_and_one_card_showing_the_newest() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g1", Sender::Known)]);
    let told = round(&mem, &c, &p, noon());
    assert_eq!(cards(&told).len(), 1, "{told:?}");
    assert_eq!(c.query_row::<i64, _, _>("SELECT COUNT(*) FROM agenda", [], |r| r.get(0)).unwrap(), 1);
    // A later mail of the thread is news: a card of its own, in the old one's place (round 2).
    put(&c, vec![sig("c", "g1", Sender::Known)]);
    let later = round(&mem, &c, &p, noon() + 60.0);
    let [Told::Card { id, supersedes, .. }] = cards(&later)[..] else { panic!("{later:?}") };
    assert_eq!(supersedes.as_deref(), Some(told[0].id()));
    assert_ne!(id, told[0].id());
}

// ---- no word of a mail ------------------------------------------------------------------------------

/// A subscriber at every level that writes what it hears to `sink`.
fn log_all(sink: Arc<Mutex<Vec<u8>>>) -> impl tracing::Subscriber + Send + Sync {
    struct Lines(Arc<Mutex<Vec<u8>>>);
    impl tracing::Subscriber for Lines {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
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

/// Every cell of every table, as text.
fn everything(c: &Connection) -> String {
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let mut out = String::new();
    for t in tables {
        let mut st = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let rows = st.query_map([], |r| (0..n).map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{v:?}"))).collect::<Result<Vec<_>, _>>()).unwrap();
        for row in rows {
            out += &format!("{t}: {:?}\n", row.unwrap());
        }
    }
    out
}

#[test]
fn a_marker_in_the_subject_and_the_body_is_in_no_table_no_log_line_and_no_result() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    let hostile = format!("{MARK} Please pay EUR 86.40 by Friday. password. {MARK}");
    *p.default_text.lock().unwrap() = Some((format!("{MARK} subject"), hostile.clone(), true));
    // The model quotes the mail back: in an amount, a day, and words of its own.
    *p.default_answer.lock().unwrap() = format!(r#"{{"asks":"pay","sure":1,"amount":"86.40","day":"Friday","line":"{MARK}","asks2":"{MARK}"}}"#);
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Stranger), sig("c", "g3", Sender::Known), sig("d", "g4", Sender::Known)]);
    p.script("c", vec![Text::Failed]);
    p.script("d", vec![Text::Mail { subject: MARK.into(), body: MARK.into(), cut: false }]);
    p.answers(vec![Ans::Said(format!("not json {MARK}")), Ans::Failed]);
    let log = Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut told = Vec::new();
    tracing::subscriber::with_default(log_all(log.clone()), || {
        for n in 0..8 {
            told.extend(round(&mem, &c, &p, noon() + n as f64));
        }
        // A pass that is stopped in the middle, and one whose answer is late.
        p.may_for.store(2, Ordering::SeqCst);
        pass(&mem, &p);
    });
    assert!(!told.is_empty());
    assert!(p.asked.lock().unwrap().iter().any(|q| q.contains(MARK)), "the model is asked about it: that is the one place");
    let logged = String::from_utf8(log.lock().unwrap().clone()).unwrap();
    assert!(!logged.contains(MARK), "the log: {logged}");
    assert!(!format!("{told:?}").contains(MARK), "the results: {told:?}");
    let tables = everything(&c);
    assert!(!tables.contains(MARK), "the tables: {tables}");
    assert!(!tables.contains("86.40") || tables.contains("A bill"), "only the sentence made here may hold a sum");
    assert!(told.iter().any(|t| matches!(t, Told::Card { title, .. } if title.starts_with("A bill of 86.40"))), "the sum is written again by plain code: {told:?}");
}

// ---- the buttons ------------------------------------------------------------------------------------

#[test]
fn what_the_person_presses_on_a_card_is_written_to_its_entry_and_only_a_mail_cards() {
    let c = db();
    let (mem, p) = (Memory::new(), Fake::new());
    put(&c, vec![sig("a", "g1", Sender::Known), sig("b", "g2", Sender::Known)]);
    let told = round(&mem, &c, &p, noon());
    let thread = |g: &str| card_key(&entry(&c, g).source_id);
    assert_eq!(cards(&told).len(), 2);
    // Open Email: the person has it in hand now.
    assert!(pressed(&c, &thread("g1"), Pressed::Opened, noon() + 5.0));
    assert_eq!(entry(&c, "g1").state, State::Done);
    // Not now: it leaves the ranking for a while and counts as waved away; it is not closed.
    assert!(pressed(&c, &thread("g2"), Pressed::NotNow, noon() + 5.0));
    let e = entry(&c, "g2");
    assert_eq!((e.state, e.dismiss_count, e.snoozed_until), (State::WaitingPerson, 1, noon() + 5.0 + DISMISS_HOLD_SECS));
    // A key that is no card's, a card pressed twice, and an entry that is not a mail's.
    assert!(!pressed(&c, "0000", Pressed::Opened, noon()));
    assert!(!pressed(&c, &thread("g1"), Pressed::NotNow, noon() + 6.0), "closed already");
    assert!(!pressed(&c, "../../etc", Pressed::Opened, noon()));
    let other = store::NewEntry {
        source: "test",
        source_id: "notes-entry".into(),
        kind: yantrik_brain::agenda::Kind::Task,
        title: "t".into(),
        title_public: true,
        state: State::Open,
        next_step: yantrik_brain::agenda::NextStep::Code,
        urgency: yantrik_brain::agenda::UrgencyFn::Constant { value: 0.5 },
        due_at: None,
        confidence: 0.5,
        hold_until: 0.0,
        created_at: None,
    };
    store::upsert(&c, &other, noon()).unwrap();
    assert!(!pressed(&c, &card_key("notes-entry"), Pressed::Opened, noon()), "only a mail's entry");
    assert_eq!(store::find(&c, "test", "notes-entry").unwrap().unwrap().state, State::Open);
}

mod round2;
