//! A minute's tokens, reckoned by the account's own count where it gives one (#2066). Nothing here
//! sleeps: time is a clock a test moves by hand, and the account is a stand-in that counts a
//! bucket the way Groq's headers say it does.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use yantrik_ml::provider::pool::headers::Observed;
use yantrik_ml::provider::pool::tiers::Refill;

use crate::fall_tests::Manual;
use crate::fit::Room;
use crate::health::Clock;
use crate::hold::Holds;
use crate::log::{Call, CallLog};
use crate::pace::Decided;
use crate::policy::{Refusal, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tests::{answer, request, Fake};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

const KEY: &str = "cloud/gpt-oss-120b";
const LIMIT: u64 = 8_000;

fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What an account that fills its minute steadily has: `level` tokens now, `LIMIT` at most,
/// `LIMIT` a minute coming back evenly.
struct Bucket {
    level: f64,
    at: Duration,
}

impl Bucket {
    fn new() -> Bucket {
        Bucket { level: LIMIT as f64, at: Duration::ZERO }
    }
    fn fill(&mut self, now: Duration) {
        let back = (now - self.at).as_secs_f64() * LIMIT as f64 / 60.0;
        self.level = (self.level + back).min(LIMIT as f64);
        self.at = now;
    }
    /// Counts `tokens` at `now`; what the answer says, or `None` when the account would refuse.
    fn take(&mut self, now: Duration, tokens: u64) -> Option<Observed> {
        self.fill(now);
        if self.level < tokens as f64 {
            return None;
        }
        self.level -= tokens as f64;
        Some(Observed {
            remaining_tokens: Some(self.level as u64),
            limit_tokens: Some(LIMIT),
            reset_tokens: Some((LIMIT as f64 - self.level) * 60.0 / LIMIT as f64),
            ..Observed::default()
        })
    }
}

fn said(remaining: u64, limit: u64, reset: f64) -> Observed {
    Observed { remaining_tokens: Some(remaining), limit_tokens: Some(limit), reset_tokens: Some(reset), ..Observed::default() }
}

fn holds() -> (Holds, Arc<Manual>) {
    let clock = Arc::new(Manual::default());
    (Holds::with_clock(clock.clone()), clock)
}

/// Call `rid` of `tokens` is sent now and the account answers with `said`.
fn call(h: &Holds, rid: u64, tokens: u64, said: &Observed) {
    h.spend(KEY, rid, tokens);
    h.hear(KEY, rid, said);
}

// ---- the ledger and the account's count, in the holds ----

#[test]
fn the_case_of_the_issue_waits_by_the_account_and_not_for_the_oldest_call_to_be_a_minute_old() {
    let (h, clock) = holds();
    let mut bucket = Bucket::new();
    call(&h, 1, 2_953, &bucket.take(clock.now(), 2_953).unwrap());
    clock.advance(ms(500));
    call(&h, 2, 3_063, &bucket.take(clock.now(), 3_063).unwrap());
    clock.advance(ms(500));
    // A second after the first: the ledger waits for the first call to be a minute old.
    assert_eq!(h.until_room(KEY, 3_749, LIMIT), s(59));
    let pace = h.pace(KEY, 3_749, LIMIT, true);
    assert_eq!(pace.decided, Decided::Account);
    assert!(pace.wait > s(10) && pace.wait < s(15), "{:?}", pace.wait);
    // What the account's own count says is there: 1,984 after the second answer, and a second of coming back.
    assert!(pace.left.is_some_and(|n| (1_980..2_200).contains(&n)), "{:?}", pace.left);
    // Waited out, the account does take it.
    clock.advance(pace.wait);
    assert!(bucket.take(clock.now(), 3_749).is_some());
}

#[test]
fn the_issue_as_it_was_seen_waits_thirty_seven_seconds_by_the_ledger_and_none_by_the_account() {
    let table = [(true, Duration::ZERO, Decided::Account), (false, s(37), Decided::Ledger)];
    for (headers, wait, decided) in table {
        let (h, clock) = holds();
        let mut bucket = Bucket::new();
        for (rid, tokens) in [(1, 2_953), (2, 3_063)] {
            let a = bucket.take(clock.now(), tokens).unwrap();
            h.spend(KEY, rid, tokens);
            if headers {
                h.hear(KEY, rid, &a);
            }
            clock.advance(ms(500));
        }
        clock.advance(ms(22_000));
        let pace = h.pace(KEY, 3_749, LIMIT, true);
        assert_eq!((pace.wait, pace.decided), (wait, decided), "headers {headers}");
    }
}

#[test]
fn two_calls_in_flight_do_not_both_take_the_same_room() {
    let (h, clock) = holds();
    call(&h, 1, 2_953, &said(5_047, LIMIT, 22.1));
    clock.advance(s(1));
    let alone = h.pace(KEY, 3_000, LIMIT, true);
    assert_eq!(alone.wait, Duration::ZERO, "5,047 and a second of coming back");
    // A call of 3,000 is on its way and has not been answered: the next takes what is left of it.
    h.spend(KEY, 2, 3_000);
    let next = h.pace(KEY, 3_000, LIMIT, true);
    assert_eq!(next.decided, Decided::Account);
    assert!(next.wait > ms(6_000) && next.wait < ms(6_300), "{:?}", next.wait);
    assert!(next.left.is_some_and(|n| n < 3_000), "{:?}", next.left);
}

#[test]
fn an_answer_that_comes_later_but_was_sent_earlier_does_not_replace_a_newer_one() {
    let (h, clock) = holds();
    h.spend(KEY, 1, 1_000);
    clock.advance(s(1));
    h.spend(KEY, 2, 1_000);
    clock.advance(ms(200));
    h.hear(KEY, 2, &said(1_000, LIMIT, 52.5));
    clock.advance(ms(300));
    // The first call's answer, counted before the second call was: it says 7,000.
    h.hear(KEY, 1, &said(7_000, LIMIT, 7.5));
    let pace = h.pace(KEY, 3_000, LIMIT, false);
    assert_eq!(pace.decided, Decided::Account);
    assert!(pace.wait > s(10), "believed 1,000, not 7,000: {:?}", pace.wait);
    // And the other way round: a newer answer replaces an older one.
    h.spend(KEY, 3, 100);
    h.hear(KEY, 3, &said(7_800, LIMIT, 1.5));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).wait, Duration::ZERO);
}

#[test]
fn an_account_that_empties_and_refills_at_a_fixed_moment_gives_nothing_before_its_reset() {
    // The ledger counts 1,000 sent; the account says 500 left and 45 s to its reset (the rest was
    // spent from somewhere else).
    // A steady account may be shorter than the ledger, never longer: the ledger says now.
    let table = [(false, s(40), Decided::Account), (true, Duration::ZERO, Decided::Ledger)];
    for (steady, wait, decided) in table {
        let (h, clock) = holds();
        call(&h, 1, 1_000, &said(500, LIMIT, 45.0));
        clock.advance(s(5));
        assert_eq!(h.until_room(KEY, 3_000, LIMIT), Duration::ZERO, "the ledger knows nothing of it");
        let pace = h.pace(KEY, 3_000, LIMIT, steady);
        assert_eq!((pace.wait, pace.decided), (wait, decided), "steady {steady}");
    }
}

#[test]
fn a_fixed_account_never_waits_less_than_the_ledger() {
    let (h, clock) = holds();
    call(&h, 1, 7_000, &said(7_000, LIMIT, 30.0));
    clock.advance(s(1));
    // The account says 7,000 left; the ledger knows 7,000 were sent a second ago.
    assert_eq!(h.until_room(KEY, 3_000, LIMIT), s(59));
    let pace = h.pace(KEY, 3_000, LIMIT, false);
    assert_eq!((pace.wait, pace.decided), (s(59), Decided::Ledger));
    let pace = h.pace(KEY, 3_000, LIMIT, true);
    assert_eq!((pace.wait, pace.decided), (Duration::ZERO, Decided::Account), "a steady one may be shorter");
}

#[test]
fn numbers_that_make_no_sense_are_not_believed() {
    let table = [
        ("more left than the limit", said(9_000, LIMIT, 20.0)),
        ("a reset past ten minutes", said(500, LIMIT, 601.0)),
        ("a limit under what a call that worked had", said(500, 900, 20.0)),
        ("no limit at all", said(500, 0, 20.0)),
        ("no reset at all", said(500, LIMIT, 0.0)),
        ("no limit said", Observed { limit_tokens: None, ..said(500, LIMIT, 20.0) }),
        ("no count said", Observed { remaining_tokens: None, ..said(500, LIMIT, 20.0) }),
        ("no reset said", Observed { reset_tokens: None, ..said(500, LIMIT, 20.0) }),
    ];
    for (what, nonsense) in table {
        for steady in [true, false] {
            let (h, clock) = holds();
            call(&h, 1, 1_000, &nonsense);
            clock.advance(s(5));
            let pace = h.pace(KEY, 3_000, LIMIT, steady);
            assert_eq!((pace.wait, pace.decided, pace.left), (h.until_room(KEY, 3_000, LIMIT), Decided::Ledger, None), "{what}, steady {steady}");
        }
    }
    // The same numbers, sensible, are believed.
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(500, LIMIT, 20.0));
    clock.advance(s(5));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Account);
}

#[test]
fn an_answer_older_than_its_own_reset_is_not_believed() {
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(500, LIMIT, 30.0));
    clock.advance(s(29));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Account);
    clock.advance(s(1));
    let pace = h.pace(KEY, 3_000, LIMIT, false);
    assert_eq!((pace.wait, pace.decided, pace.left), (Duration::ZERO, Decided::Ledger, None));
}

#[test]
fn a_call_the_ledger_does_not_know_is_not_matched_to_an_answer() {
    let (h, clock) = holds();
    h.hear(KEY, 9, &said(500, LIMIT, 45.0));
    clock.advance(s(1));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Ledger);
}

#[test]
fn an_account_with_no_headers_waits_to_the_second_as_today() {
    let (h, clock) = holds();
    for (rid, tokens) in [(1, 2_953), (2, 3_063), (3, 900)] {
        h.spend(KEY, rid, tokens);
        clock.advance(ms(700));
    }
    for _ in 0..70 {
        for need in [500, 3_749, 7_999, 8_000] {
            for steady in [true, false] {
                let pace = h.pace(KEY, need, LIMIT, steady);
                assert_eq!((pace.wait, pace.decided, pace.left), (h.until_room(KEY, need, LIMIT), Decided::Ledger, None), "{need} at {:?}", clock.now());
            }
        }
        clock.advance(s(1));
    }
}

#[test]
fn a_refusal_drops_the_account_s_count_and_a_doubted_account_is_on_the_ledger_for_five_minutes() {
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(500, LIMIT, 45.0));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Account);
    h.unsay(KEY);
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Ledger);
    call(&h, 2, 1_000, &said(500, LIMIT, 45.0));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Account, "unsaying is not doubting: the next answer is believed");
    h.doubt(KEY);
    let begun = clock.now();
    for (rid, at) in [(10, 0), (11, 120), (12, 299)] {
        clock.advance((s(at) + begun).saturating_sub(clock.now()));
        call(&h, rid, 10, &said(500, LIMIT, 45.0));
        assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Ledger, "{at} s after");
    }
    clock.advance(s(2));
    call(&h, 13, 10, &said(500, LIMIT, 45.0));
    assert_eq!(h.pace(KEY, 3_000, LIMIT, false).decided, Decided::Account, "five minutes are over");
}

// ---- the whole gateway, against a stand-in account ----

/// `Fake`'s accounts, with a room of `LIMIT` tokens a minute that fills `refill`.
struct Metered {
    inner: Fake,
    refill: Refill,
}

impl Accounts for Metered {
    fn models(&self) -> Vec<ModelInfo> {
        self.inner.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        self.inner.target(account, model)
    }
    fn private_mode(&self) -> bool {
        self.inner.private_mode()
    }
    fn room(&self, _account: &str, _model: &str) -> Room {
        Room { per_minute: Some(LIMIT), refill: self.refill, ..Room::default() }
    }
}

/// An account that counts what it is sent in a bucket, says what is left when `headers` is set,
/// and answers 429 when the bucket is short (or `refuse` is set). A wait moves the clock.
pub(crate) struct Account {
    pub(crate) clock: Arc<Manual>,
    bucket: Mutex<Bucket>,
    headers: bool,
    pub(crate) refuse: AtomicBool,
    /// Refuse the next call only, naming this many seconds.
    pub(crate) refuse_once: Mutex<Option<u64>>,
    pub(crate) waits: Mutex<Vec<Duration>>,
    sent: Mutex<Vec<u64>>,
    /// Looked at while a wait is waited.
    pub(crate) watch: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl Upstream for Account {
    fn chat(&self, _base_url: &str, _key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
        let tokens = (body.len() as u64).div_ceil(4);
        self.sent.lock().unwrap().push(tokens);
        let once = self.refuse_once.lock().unwrap().take();
        let taken = if once.is_some() || self.refuse.load(Ordering::SeqCst) { None } else { self.bucket.lock().unwrap().take(self.clock.now(), tokens) };
        let (status, text, retry_after) = match &taken {
            Some(_) => (200, json!({"choices": [{"message": {"content": "hello"}}]}), None),
            None => (429, json!({"error": {"message": "Rate limit reached on tokens per minute (TPM)"}}), Some(s(once.unwrap_or(2)))),
        };
        let observed = taken.filter(|_| self.headers).unwrap_or_default();
        Ok(Reply { status, content_type: "application/json".into(), retry_after, observed, body: Box::new(Cursor::new(text.to_string().into_bytes())) })
    }
    fn wait(&self, d: Duration) {
        self.waits.lock().unwrap().push(d);
        if let Some(watch) = &*self.watch.lock().unwrap() {
            watch();
        }
        self.clock.advance(d);
    }
}

pub(crate) struct Rig {
    pub(crate) g: Gateway,
    pub(crate) up: Arc<Account>,
    pub(crate) clock: Arc<Manual>,
    pub(crate) pi: String,
}

pub(crate) fn rig(headers: bool, refill: Refill) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let pi = mint().unwrap();
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    let clock = Arc::new(Manual::default());
    let up = Arc::new(Account { clock: clock.clone(), bucket: Mutex::new(Bucket::new()), headers, refuse: AtomicBool::new(false), refuse_once: Mutex::default(), waits: Mutex::default(), sent: Mutex::default(), watch: Mutex::default() });
    let g = Gateway {
        tokens,
        accounts: Arc::new(Metered { inner: Fake { private_mode: false, cloud: crate::policy::Sharing::Share, lane: None }, refill }),
        upstream: up.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(),
        health: Default::default(),
        holds: Arc::new(Holds::with_clock(clock.clone())),
        ahead: Default::default(),
    };
    Rig { g, up, clock, pi }
}

/// A call of about `tokens` tokens: the page it carries is padded to that.
pub(crate) fn ask(r: &Rig, tokens: u64) -> (u16, Call) {
    let body = |pad: usize| json!({"model": KEY, "messages": [{"role": "user", "content": "x".repeat(pad)}]});
    let overhead = crate::fit::estimate(&body(0));
    let (status, _) = answer(&r.g, &request("POST", "/v1/chat/completions", Some(&r.pi), body(((tokens - overhead) * 4) as usize)));
    (status, r.g.log.recent().pop().unwrap())
}

fn waited(r: &Rig) -> Duration {
    r.up.waits.lock().unwrap().iter().sum()
}

#[test]
fn the_issue_end_to_end_the_third_call_waits_under_fifteen_seconds_with_the_headers_and_a_minute_without() {
    let table = [(true, Refill::Steady, Decided::Account), (false, Refill::Steady, Decided::Ledger), (true, Refill::Fixed, Decided::Ledger)];
    let mut by_headers = Vec::new();
    for (headers, refill, decided) in table {
        let r = rig(headers, refill);
        let mut third = None;
        for tokens in [2_953, 3_063, 3_749] {
            let (status, row) = ask(&r, tokens);
            assert_eq!(status, 200, "{tokens}: {row:?}");
            r.clock.advance(ms(500));
            third = Some(row);
        }
        let row = third.unwrap();
        // One wait at the most: the third call's.
        by_headers.push(waited(&r));
        assert_eq!(row.paced.as_ref().map(|p| p.decided.as_str()), Some(decided.as_str()), "headers {headers}, {refill:?}");
        assert_eq!(row.waited_ms, waited(&r).as_millis() as u64, "the log says how long it waited");
        assert_eq!(row.status, 200, "the account took the call after the wait");
    }
    assert!(by_headers[0] > s(10) && by_headers[0] < s(15), "{:?}", by_headers[0]);
    assert!(by_headers[1] > s(55), "{:?}", by_headers[1]);
    assert!(by_headers[2] > s(55), "a tier that does not fill steadily waits for the minute: {:?}", by_headers[2]);
}

#[test]
fn the_log_row_says_what_the_account_said_was_left_and_which_reckoning_decided() {
    let r = rig(true, Refill::Steady);
    let (_, first) = ask(&r, 2_953);
    assert_eq!(first.paced.as_ref().map(|p| (p.decided.as_str(), p.left)), Some(("ledger", None)), "nothing said yet");
    r.clock.advance(ms(500));
    let (_, second) = ask(&r, 3_063);
    assert_eq!(second.paced.as_ref().map(|p| (p.decided.as_str(), p.left.is_some())), Some(("ledger", true)), "room for it by both counts: the ledger's word");
    r.clock.advance(ms(500));
    let (_, second) = ask(&r, 3_749);
    let paced = second.paced.clone().unwrap();
    assert_eq!(paced.decided, "account");
    assert!(paced.left.is_some_and(|n| (1_980..2_200).contains(&n)), "{paced:?}");
    // Only numbers and a word: the row names nothing it did not name before.
    let line = serde_json::to_string(&Call { paced: Some(paced), ..second }).unwrap();
    assert!(line.contains(r#""paced":{"decided":"account","left":"#), "{line}");
}

#[test]
fn a_429_that_comes_after_the_account_said_now_puts_it_back_on_the_ledger_for_five_minutes() {
    let r = rig(true, Refill::Steady);
    ask(&r, 2_953);
    r.clock.advance(ms(500));
    ask(&r, 3_063);
    r.clock.advance(ms(500));
    // The account's count lets the third call go after 12 s where the ledger would wait 59, and
    // the account refuses it.
    r.up.refuse.store(true, Ordering::SeqCst);
    let (status, row) = ask(&r, 3_749);
    assert_eq!(status, 429, "the 429's own wait and answer stay as they are");
    assert_eq!(row.paced.as_ref().map(|p| p.decided.as_str()), Some("refusal"), "{row:?}");
    r.up.refuse.store(false, Ordering::SeqCst);
    let begun = r.clock.now();
    for at in [20, 200, 280] {
        r.clock.advance((s(at) + begun).saturating_sub(r.clock.now()));
        let (status, row) = ask(&r, 100);
        assert_eq!((status, row.paced.map(|p| (p.decided, p.left))), (200, Some(("ledger".to_string(), None))), "{at} s on");
    }
    r.clock.advance(s(60));
    ask(&r, 100);
    let (_, row) = ask(&r, 100);
    assert!(row.paced.is_some_and(|p| p.left.is_some()), "after five minutes the account's count is read again");
}

#[test]
fn a_429_names_its_wait_and_holds_the_account_whatever_the_headers_said() {
    let r = rig(true, Refill::Steady);
    ask(&r, 2_000);
    r.up.refuse.store(true, Ordering::SeqCst);
    let (status, row) = ask(&r, 500);
    assert_eq!(status, 429);
    assert_eq!(row.paced.as_ref().map(|p| p.decided.as_str()), Some("refusal"));
    assert!(r.g.holds.refusing("cloud").is_some(), "refuse and the wait it names stay as they are");
    assert_eq!(r.g.holds.pace(KEY, 500, LIMIT, true).decided, Decided::Ledger, "after one the header's count is dropped");
}
