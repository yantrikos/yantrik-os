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
use crate::pace::{Decided, ANSWER_HELD};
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
    assert!(next.wait > ms(9_900) && next.wait < ms(10_000), "room for both, and for both answers: {:?}", next.wait);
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
    let pace = h.pace(KEY, 7_000, LIMIT, true);
    assert_eq!(pace.decided, Decided::Account);
    assert!(pace.wait > s(45) && pace.wait < s(47), "believed 1,000, not 7,000: {:?}", pace.wait);
    // And the other way round: a newer answer replaces an older one.
    h.spend(KEY, 3, 100);
    h.hear(KEY, 3, &said(7_800, LIMIT, 1.5));
    assert_eq!(h.pace(KEY, 7_000, LIMIT, true).wait, Duration::ZERO);
}

#[test]
fn an_account_not_known_to_fill_steadily_waits_by_the_ledger_whatever_it_says() {
    // Little left and a reset soon; much left; a reset of six minutes, longer than a call may wait (the review:
    // such a call was not made to wait at all).
    for theirs in [said(500, LIMIT, 45.0), said(7_000, LIMIT, 30.0), said(10, LIMIT, 360.0)] {
        for sent in [1_000, 7_000] {
            let (h, clock) = holds();
            call(&h, 1, sent, &theirs);
            clock.advance(s(1));
            let pace = h.pace(KEY, 3_000, LIMIT, false);
            assert_eq!((pace.wait, pace.decided, pace.left), (h.until_room(KEY, 3_000, LIMIT), Decided::Ledger, None), "{theirs:?} after {sent}");
        }
    }
    // The count of one that fills steadily decides, less than the ledger's or more: it knows what another machine sent.
    let (h, clock) = holds();
    call(&h, 1, 7_000, &said(7_000, LIMIT, 30.0));
    clock.advance(s(1));
    assert_eq!(h.until_room(KEY, 3_000, LIMIT), s(59));
    let pace = h.pace(KEY, 3_000, LIMIT, true);
    assert_eq!((pace.wait, pace.decided), (Duration::ZERO, Decided::Account));
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(500, LIMIT, 45.0));
    clock.advance(s(5));
    let pace = h.pace(KEY, 3_000, LIMIT, true);
    assert_eq!((pace.wait, pace.decided), (ms(11_536), Decided::Account), "500 of 8,000 and 45 s to a full one: 3,256 after 16.5 s, five of them gone");
    // Never longer than a minute, whatever it says.
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(0, LIMIT, 61.0));
    clock.advance(ms(1));
    assert_eq!(h.pace(KEY, 8_000, LIMIT, true).wait, s(60));
}

#[test]
fn room_is_taken_in_the_step_that_finds_it() {
    let (h, clock) = holds();
    call(&h, 1, 6_000, &said(2_000, LIMIT, 45.0));
    // Two calls found the same wait, and come back when it is over.
    let wait = h.take(KEY, 2, 3_000, LIMIT, true).wait;
    assert_eq!(h.take(KEY, 3, 3_000, LIMIT, true).wait, wait, "a call that waits is not counted");
    clock.advance(wait + ms(250));
    assert_eq!(h.take(KEY, 2, 3_000, LIMIT, true).wait, Duration::ZERO);
    let second = h.take(KEY, 3, 3_000, LIMIT, true);
    assert!(second.wait > s(20), "the first took it: {second:?}");
    assert_eq!(h.used_last_minute(KEY), 9_000, "the second is still not counted");
}

#[test]
fn a_count_near_the_largest_number_does_not_wrap() {
    let (h, _clock) = holds();
    for rid in 1..=3 {
        h.spend(KEY, rid, 10);
        h.correct(KEY, rid, u64::MAX - 1);
    }
    assert_eq!(h.used_last_minute(KEY), u64::MAX);
    assert_eq!(h.until_room(KEY, 100, LIMIT), s(60));
}

#[test]
fn numbers_that_make_no_sense_are_not_believed() {
    let table = [
        ("more left than the limit", said(9_000, LIMIT, 20.0)),
        ("a reset past the minute it is about", said(500, LIMIT, 62.0)),
        ("a limit under what a call that worked had", said(500, 900, 20.0)),
        ("no limit at all", said(500, 0, 20.0)),
        ("no reset at all", said(500, LIMIT, 0.0)),
        ("no limit said", Observed { limit_tokens: None, ..said(500, LIMIT, 20.0) }),
        ("no count said", Observed { remaining_tokens: None, ..said(500, LIMIT, 20.0) }),
        ("no reset said", Observed { reset_tokens: None, ..said(500, LIMIT, 20.0) }),
    ];
    for (what, nonsense) in table {
        let (h, clock) = holds();
        call(&h, 1, 1_000, &nonsense);
        clock.advance(s(5));
        let pace = h.pace(KEY, 7_500, LIMIT, true);
        assert_eq!((pace.wait, pace.decided, pace.left), (h.until_room(KEY, 7_500, LIMIT), Decided::Ledger, None), "{what}");
    }
    // The same numbers, sensible, are believed.
    let (h, clock) = holds();
    call(&h, 1, 1_000, &said(500, LIMIT, 20.0));
    clock.advance(s(5));
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Account);
}

/// Past its reset everything is there again: the count was dropped at that moment, and the ledger, which holds the whole last
/// minute, made a person wait 14 s and every step of an agent 56 s before an account that was full (review of #2081).
#[test]
fn an_account_that_is_full_again_is_believed_for_a_minute() {
    let (h, clock) = holds();
    call(&h, 1, 7_800, &said(200, LIMIT, 58.5));
    h.heard.settle(KEY, 1, 7_700, 20);
    clock.advance(s(10));
    assert_eq!(h.until_room(KEY, 5_000, LIMIT), s(50), "by the ledger");
    let pace = h.pace(KEY, 5_000, LIMIT, true);
    assert_eq!((pace.wait, pace.left, pace.decided), (Duration::ZERO, Some(LIMIT), Decided::Account));
    // Full, less what was sent since: never more than the limit, however long ago.
    h.spend(KEY, 2, 5_000);
    clock.advance(s(40));
    let pace = h.pace(KEY, 1_000, LIMIT, true);
    assert_eq!((pace.left, pace.decided), (Some(LIMIT - 5_000 - ANSWER_HELD), Decided::Account));
    clock.advance(s(10));
    assert_eq!(h.pace(KEY, 100, LIMIT, true).decided, Decided::Ledger, "a minute after the answer nothing is known any more");
}

#[test]
fn a_call_sent_again_is_counted_though_its_row_is_gone() {
    let (h, clock) = holds();
    h.spend(KEY, 1, 3_000);
    clock.advance(s(61));
    h.spend("cloud/other", 2, 10);
    assert_eq!(h.sent(KEY, 1), None);
    h.resent(KEY, 1, 3_000);
    h.resent(KEY, 1, 3_000);
    assert_eq!((h.used_last_minute(KEY), h.sent(KEY, 1)), (3_000, Some((clock.now(), 3_000))));
}

#[test]
fn a_call_the_ledger_does_not_know_is_not_matched_to_an_answer() {
    let (h, clock) = holds();
    h.hear(KEY, 9, &said(500, LIMIT, 45.0));
    clock.advance(s(1));
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Ledger);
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
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Account);
    h.unsay(KEY);
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Ledger);
    call(&h, 2, 1_000, &said(500, LIMIT, 45.0));
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Account, "unsaying is not doubting: the next answer is believed");
    h.doubt(KEY);
    let begun = clock.now();
    for (rid, at) in [(10, 0), (11, 120), (12, 299)] {
        clock.advance((s(at) + begun).saturating_sub(clock.now()));
        call(&h, rid, 1_000, &said(500, LIMIT, 45.0));
        assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Ledger, "{at} s after");
    }
    clock.advance(s(2));
    call(&h, 13, 1_000, &said(500, LIMIT, 45.0));
    assert_eq!(h.pace(KEY, 7_500, LIMIT, true).decided, Decided::Account, "five minutes are over");
}

// ---- the whole gateway, against a stand-in account ----

/// `Fake`'s accounts, with a room of `LIMIT` tokens a minute that fills `refill`.
struct Metered {
    inner: Fake,
    refill: Refill,
    paused: Arc<AtomicBool>,
    /// The minute as it is known: ours, or what the account said.
    minute: Mutex<Option<u64>>,
}

impl Accounts for Metered {
    fn models(&self) -> Vec<ModelInfo> {
        self.inner.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        self.inner.target(account, model)
    }
    fn private_mode(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
    fn room(&self, _account: &str, _model: &str) -> Room {
        Room { per_minute: *self.minute.lock().unwrap(), refill: self.refill, ..Room::default() }
    }
    fn learn_minute(&self, _account: &str, _model: &str, limit: u64) {
        *self.minute.lock().unwrap() = Some(limit);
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
    /// That one refusal is for the requests: it says how many tokens there are.
    has_tokens: AtomicBool,
    /// The limit it says it has, in place of its own.
    claims: Mutex<Option<u64>>,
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
        let mut observed = taken.filter(|_| self.headers).unwrap_or_default();
        if let Some(limit) = *self.claims.lock().unwrap() {
            observed.limit_tokens = Some(limit);
        }
        if once.is_some() && self.has_tokens.load(Ordering::SeqCst) {
            let mut bucket = self.bucket.lock().unwrap();
            bucket.fill(self.clock.now());
            observed = said(bucket.level as u64, LIMIT, (LIMIT as f64 - bucket.level) * 60.0 / LIMIT as f64 + 0.001);
        }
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
    let up = Arc::new(Account { clock: clock.clone(), bucket: Mutex::new(Bucket::new()), headers, refuse: AtomicBool::new(false), refuse_once: Mutex::default(), has_tokens: AtomicBool::new(false), claims: Mutex::default(), waits: Mutex::default(), sent: Mutex::default(), watch: Mutex::default() });
    let g = Gateway {
        tokens,
        accounts: Arc::new(Metered { inner: Fake { private_mode: false, cloud: crate::policy::Sharing::Share, lane: None }, refill, paused: Default::default(), minute: Mutex::new(Some(LIMIT)) }),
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
    assert_eq!(second.paced.as_ref().map(|p| (p.decided.as_str(), p.left.is_some())), Some(("account", true)), "its own count, once it has said one");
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

/// The review ran the issue's case with two calls of 3,749 at once: they believed the same number, and the second
/// was refused. Here the second arrives while the first sits its wait out.
#[test]
fn two_calls_that_wait_together_are_both_taken() {
    struct Crowded {
        account: Arc<Account>,
        second: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    }
    impl Upstream for Crowded {
        fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
            self.account.chat(base_url, key, body)
        }
        fn wait(&self, d: Duration) {
            // Before the first wait is over, another call is taken in whole.
            let second = self.second.lock().unwrap().take();
            if let Some(second) = second {
                second();
            }
            self.account.wait(d);
        }
    }
    let r = rig(true, Refill::Steady);
    ask(&r, 2_953);
    r.clock.advance(ms(500));
    ask(&r, 3_063);
    r.clock.advance(ms(500));
    let (up, pi, holds) = (r.up.clone(), r.pi.clone(), r.g.holds.clone());
    let clock = r.clock.clone();
    let taken = up.clone();
    // The other call finds room after its own wait and is sent; its answer is heard.
    let second = move || {
        let wait = holds.take(KEY, 99, 3_749, LIMIT, true).wait;
        clock.advance(wait + ms(250));
        assert_eq!(holds.take(KEY, 99, 3_749, LIMIT, true).wait, Duration::ZERO);
        let said = taken.bucket.lock().unwrap().take(clock.now(), 3_749).expect("the account has room for the first to come back");
        holds.hear(KEY, 99, &said);
    };
    let crowded = Rig { g: Gateway { upstream: Arc::new(Crowded { account: up.clone(), second: Mutex::new(Some(Box::new(second))) }), ..r.g }, up, clock: r.clock, pi };
    let (status, row) = ask(&crowded, 3_749);
    assert_eq!((status, row.paced.as_ref().map(|p| p.decided.as_str())), (200, Some("account")), "{row:?}");
    assert_eq!(crowded.up.sent.lock().unwrap().len(), 3, "sent once, not refused and sent again");
    assert!(waited(&crowded) > s(25) && waited(&crowded) < s(65), "{:?}", waited(&crowded));
}

/// An account that is always being filled by somebody else: the call waits as long as one may and then goes, counted
/// once; the refusal it may get says nothing against the account's own count.
#[test]
fn a_call_that_never_finds_room_goes_when_its_time_is_used_up() {
    struct Busy {
        account: Arc<Account>,
        holds: Arc<Holds>,
        rid: std::sync::atomic::AtomicU64,
    }
    impl Upstream for Busy {
        fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
            self.account.chat(base_url, key, body)
        }
        fn wait(&self, d: Duration) {
            self.account.wait(d);
            self.holds.spend(KEY, self.rid.fetch_add(1, Ordering::SeqCst), 3_000);
        }
    }
    let r = rig(true, Refill::Steady);
    ask(&r, 6_000);
    r.clock.advance(ms(500));
    let busy = Busy { account: r.up.clone(), holds: r.g.holds.clone(), rid: 1_000.into() };
    let r = Rig { g: Gateway { upstream: Arc::new(busy), ..r.g }, up: r.up, clock: r.clock, pi: r.pi };
    *r.up.refuse_once.lock().unwrap() = Some(2);
    let begun = r.clock.now();
    let (status, row) = ask(&r, 3_749);
    assert_eq!(status, 200, "sent again after the wait the refusal named");
    assert!(r.clock.now() - begun < s(75), "the minute's budget and the 429's own waits: {:?}", r.clock.now() - begun);
    assert_eq!(row.paced.as_ref().map(|p| p.decided.as_str()), Some("refusal"));
    // Not doubted: the next answer is believed again.
    r.clock.advance(s(61));
    ask(&r, 100);
    let (_, row) = ask(&r, 100);
    assert!(row.paced.is_some_and(|p| p.left.is_some()), "the account's count is still read");
}

/// Stop pressed, or everything paused, while a call waits: it was never sent, so the person's next question does
/// not wait for its tokens (the review: 39.6 s in place of 11.5).
#[test]
fn a_call_that_ends_in_its_wait_is_not_counted() {
    struct Ends {
        account: Arc<Account>,
        by: Box<dyn Fn() + Send + Sync>,
    }
    impl Upstream for Ends {
        fn chat(&self, base_url: &str, key: Option<&str>, body: &[u8]) -> Result<Reply, Unreachable> {
            self.account.chat(base_url, key, body)
        }
        fn wait(&self, d: Duration) {
            self.account.wait(d);
            (self.by)();
        }
    }
    let paused = Arc::new(AtomicBool::new(false));
    let flag = paused.clone();
    let stop: Box<dyn Fn() + Send + Sync> = Box::new(|| crate::interrupt::cancel_handle().expect("a call that can be stopped")());
    let pause: Box<dyn Fn() + Send + Sync> = Box::new(move || flag.store(true, Ordering::SeqCst));
    for (what, by, expected) in [("stopped", stop, Some(409)), ("paused", pause, None)] {
        let r = rig(true, Refill::Steady);
        ask(&r, 2_953);
        ask(&r, 3_063);
        let accounts = Arc::new(Metered { inner: Fake { private_mode: false, cloud: crate::policy::Sharing::Share, lane: None }, refill: Refill::Steady, paused: paused.clone(), minute: Mutex::new(Some(LIMIT)) });
        let r = Rig { g: Gateway { accounts, upstream: Arc::new(Ends { account: r.up.clone(), by }), ..r.g }, up: r.up, clock: r.clock, pi: r.pi };
        let (_client, server) = crate::interrupt_tests::pair();
        let _scope = r.g.register_call(&server).unwrap();
        let (status, row) = ask(&r, 3_749);
        assert!(status >= 400 && expected.is_none_or(|e| e == status), "{what}: {status} {row:?}");
        assert_eq!(r.up.sent.lock().unwrap().len(), 2, "{what}: nothing was sent");
        assert_eq!((r.g.holds.sent(KEY, row.rid), r.g.holds.requests_last_minute(KEY)), (None, 2), "{what}: nor counted");
    }
}

/// A key somebody typed in, on the first run or after a restart: nothing is known of its minute. Its first answer says it,
/// and the third request waits by the account's count, not until the account refuses it.
#[test]
fn an_account_whose_minute_is_not_known_says_it_with_its_first_answer() {
    for (refill, learned) in [(Refill::Steady, Some(LIMIT)), (Refill::Fixed, None)] {
        let r = rig(true, refill);
        let accounts = Arc::new(Metered { inner: Fake { private_mode: false, cloud: crate::policy::Sharing::Share, lane: None }, refill, paused: Default::default(), minute: Mutex::default() });
        let r = Rig { g: Gateway { accounts: accounts.clone(), ..r.g }, up: r.up, clock: r.clock, pi: r.pi };
        let (_, first) = ask(&r, 2_953);
        assert_eq!(first.paced, None, "nothing to reckon with yet");
        assert_eq!(*accounts.minute.lock().unwrap(), learned, "{refill:?}: only a server whose headers were measured is believed");
        r.clock.advance(ms(500));
        ask(&r, 3_063);
        r.clock.advance(ms(500));
        let (status, third) = ask(&r, 3_749);
        assert_eq!(status, if learned.is_some() { 200 } else { 429 }, "{refill:?}");
        let decided = third.paced.map(|p| p.decided);
        assert_eq!(decided.as_deref(), Some(if learned.is_some() { "account" } else { "refusal" }), "{refill:?}");
    }
}

/// Groq takes ten requests a minute as well. A refusal for that says that the tokens are there: the account's count is
/// believed as before, where it cost five minutes of waits by the ledger (review of #2081: 59 s for every second call).
#[test]
fn a_refusal_for_the_requests_does_not_cost_the_account_its_word() {
    let r = rig(true, Refill::Steady);
    ask(&r, 2_000);
    r.clock.advance(ms(500));
    r.up.has_tokens.store(true, Ordering::SeqCst);
    *r.up.refuse_once.lock().unwrap() = Some(2);
    let (status, row) = ask(&r, 3_000);
    assert_eq!((status, row.paced.as_ref().map(|p| p.decided.as_str())), (200, Some("refusal")), "waited as it named, and sent again");
    // The answer said nothing of its tokens (it may have been stopped): the call sent again is counted all the same.
    assert!((4_990..=5_000).contains(&r.g.holds.used_last_minute(KEY)), "{}", r.g.holds.used_last_minute(KEY));
    let mut waits = Vec::new();
    for _ in 0..6 {
        r.clock.advance(ms(500));
        let before = r.clock.now();
        let (status, row) = ask(&r, 3_000);
        assert_eq!((status, row.paced.map(|p| p.decided)), (200, Some("account".to_string())));
        waits.push(r.clock.now() - before);
    }
    assert!(waits.iter().all(|w| *w < s(25)), "{waits:?}");
}

#[test]
fn a_minute_smaller_than_the_call_it_answered_is_not_learned() {
    let r = rig(true, Refill::Steady);
    let accounts = Arc::new(Metered { inner: Fake { private_mode: false, cloud: crate::policy::Sharing::Share, lane: None }, refill: Refill::Steady, paused: Default::default(), minute: Mutex::default() });
    let r = Rig { g: Gateway { accounts: accounts.clone(), ..r.g }, up: r.up, clock: r.clock, pi: r.pi };
    r.up.claims.lock().unwrap().replace(1_000);
    ask(&r, 5_560);
    assert_eq!(*accounts.minute.lock().unwrap(), None, "the answer itself disproves it");
    ask(&r, 900);
    assert_eq!(*accounts.minute.lock().unwrap(), Some(1_000), "nothing speaks against it now");
}

/// Measured with a real free Groq key: with 4,025 left a call of 3,858 was refused, because the account holds room for the
/// answer as well. And that one refusal cost five minutes by the ledger, 57 s for the next answer.
#[test]
fn the_room_for_the_answer_is_counted_and_a_narrow_refusal_is_forgiven() {
    let (h, clock) = holds();
    call(&h, 1, 2_993, &said(4_025, LIMIT, 29.8));
    clock.advance(ms(1));
    let pace = h.pace(KEY, 3_858, LIMIT, true);
    assert!(pace.wait > ms(600) && pace.wait < ms(700), "{pace:?}");
    // A call as large as the whole minute is not asked for more than there can be.
    assert!(h.pace(KEY, LIMIT, LIMIT, true).wait <= s(60));

    let r = rig(true, Refill::Steady);
    ask(&r, 2_953);
    r.clock.advance(ms(500));
    *r.up.refuse_once.lock().unwrap() = Some(2);
    let (status, row) = ask(&r, 3_063);
    assert_eq!((status, row.paced.map(|p| p.decided)), (200, Some("refusal".to_string())));
    r.clock.advance(ms(500));
    let (status, row) = ask(&r, 3_749);
    assert_eq!((status, row.paced.as_ref().map(|p| p.decided.as_str())), (200, Some("account")), "the answer to the call sent again is heard");
    assert!(row.waited_ms < 15_000, "{row:?}");
}

#[test]
fn what_came_from_the_cache_is_given_back_and_a_long_answer_took_more() {
    let left = |cached, completion| {
        let (h, _clock) = holds();
        call(&h, 1, 4_000, &said(3_000, LIMIT, 37.5));
        h.heard.settle(KEY, 1, cached, completion);
        h.heard.settle(KEY, 2, 9_999, 0);
        let pace = h.pace(KEY, 7_000, LIMIT, true);
        (pace.left.unwrap(), pace.wait.as_millis() as u64)
    };
    // 7,256 needed, 8,000 a minute: 133.3 a second, whatever was given back.
    assert_eq!(left(0, 40), (3_000, 31_920));
    assert_eq!(left(1_536, 40), (4_536, 20_400));
    assert_eq!(left(0, 1_256), (2_000, 39_420));
    assert_eq!(left(0, 99_999).0, 0);
    assert_eq!(left(99_999, 0).0, LIMIT - 1);
}
