//! An account that says its day is learned from, kept, and forgotten with its sign-in (#2066).

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use yantrik_ml::asked::{BY_ITSELF, HEADER, KEPT_CODE};
use yantrik_ml::provider::pool::headers::Observed;

use crate::learned::{who, Learned};
use crate::log::CallLog;
use crate::policy::{Refusal, Sharing, Target};
use crate::server::{Accounts, Gateway, ModelInfo};
use crate::tests::{answer, request, Fake};
use crate::tokens::{mint, Grant, Tokens};
use crate::upstream::{Reply, Unreachable, Upstream};

const GROQ: &str = "https://api.groq.com/openai/v1";

fn path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gateway-learned-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("gateway-learned.json")
}

fn target(base: &str, key: &str) -> Target {
    Target { way: Default::default(), account: "cloud".into(), model: "m".into(), base_url: base.into(), key: Some(key.into()), reasoning: yantrik_ml::model_caps::Reasoning::None, efforts: Vec::new(), local: false, forwards: false, unasked: false, sharing: Sharing::Share, provider: "Groq".into(), tight: false }
}

// ---- the store ----

#[test]
fn what_an_account_said_is_kept_per_model_and_a_later_answer_replaces_it() {
    let l = Learned::default();
    l.note("cloud/a", "w1", 100);
    l.note("cloud/b", "w1", 1_000);
    assert_eq!((l.per_day("cloud/a", "w1"), l.per_day("cloud/b", "w1"), l.per_day("cloud/c", "w1")), (Some(100), Some(1_000), None));
    l.note("cloud/a", "w1", 1_000);
    assert_eq!(l.per_day("cloud/a", "w1"), Some(1_000), "a later answer that says otherwise replaces it");
    assert_eq!((l.said("cloud/a"), l.said("cloud/b"), l.said("cloud/c")), (Some(1_000), Some(1_000), None), "each model has its own day");
}

/// A paid key took the place of a free one: what the free one said of another model kept the companion from the account.
#[test]
fn a_new_sign_in_that_speaks_takes_everything_the_old_one_said_of_the_account_away() {
    let l = Learned::default();
    l.note("cloud/a", "free", 100);
    l.note("cloud/b", "free", 100);
    l.note("cloudy/a", "free", 100);
    l.note("cloud/a", "paid", 1_000);
    assert_eq!((l.said("cloud/a"), l.said("cloud/b"), l.said("cloudy/a")), (Some(1_000), None, Some(100)));
    l.note("cloud/b", "paid", 100);
    assert_eq!((l.most_said("cloud"), l.most_said("nobody")), (Some(1_000), None));
    l.keep_only(&["cloudy"]);
    assert_eq!((l.said("cloud/a"), l.said("cloudy/a")), (None, Some(100)), "an account that was removed");
}

#[test]
fn a_new_key_or_a_new_address_forgets_it() {
    let l = Learned::default();
    l.note("cloud/m", &who(&target(GROQ, "key-1")), 100);
    assert_eq!(l.per_day("cloud/m", &who(&target(GROQ, "key-1"))), Some(100));
    assert_eq!(l.per_day("cloud/m", &who(&target(GROQ, "key-2"))), None, "a new key");
    assert_eq!(l.per_day("cloud/m", &who(&target(GROQ, "key-1"))), None, "and it stays forgotten, not merely hidden");
    l.note("cloud/m", &who(&target(GROQ, "key-1")), 100);
    assert_eq!(l.per_day("cloud/m", &who(&target("https://api.groq.com/openai/v2", "key-1"))), None, "a new address");
}

#[test]
fn the_fingerprint_gives_the_key_back_to_no_one() {
    let w = who(&target(GROQ, "gsk_SECRET_KEY_VALUE"));
    assert!(!w.is_empty() && w.len() <= 32 && !w.contains("SECRET") && !w.contains("gsk"), "{w}");
    assert_ne!(w, who(&target(GROQ, "gsk_SECRET_KEY_VALUF")));
    assert_ne!(who(&target(GROQ, "a")), who(&Target { key: None, ..target(GROQ, "a") }));
}

#[test]
fn what_was_learned_is_there_after_a_restart_and_nothing_else_is_in_the_file() {
    let p = path("restart");
    let first = Learned::with_state(p.clone());
    first.note("cloud/m", "w1", 100);
    let second = Learned::with_state(p.clone());
    assert_eq!(second.per_day("cloud/m", "w1"), Some(100));
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("key") && text.contains("100"), "{text}");
    // The new key is forgotten in the file too.
    assert_eq!(second.per_day("cloud/m", "w2"), None);
    assert_eq!(Learned::with_state(p).per_day("cloud/m", "w1"), None);
}

#[test]
fn a_missing_or_garbled_file_is_nothing_learned() {
    assert_eq!(Learned::with_state(path("missing")).per_day("a/m", "w"), None);
    let p = path("garbled");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    for text in ["not json", r#"{"a/m":{"per_day":"many","who":"w"}}"#, r#"{"a/m":[1]}"#] {
        std::fs::write(&p, text).unwrap();
        assert_eq!(Learned::with_state(p.clone()).per_day("a/m", "w"), None, "{text}");
    }
}

#[test]
fn the_store_stays_small() {
    let l = Learned::default();
    for n in 0..1_000 {
        l.note(&format!("a/m{n}"), "w", 100);
    }
    let kept = (0..1_000).filter(|n| l.per_day(&format!("a/m{n}"), "w").is_some()).count();
    assert!(kept > 0 && kept <= 256, "{kept}");
}

// ---- the gateway ----

/// Accounts whose one cloud account is at `base` with `key`, both changeable.
struct Typed {
    inner: Fake,
    base: Mutex<String>,
    key: Mutex<String>,
}

impl Accounts for Typed {
    fn models(&self) -> Vec<ModelInfo> {
        self.inner.models()
    }
    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let t = self.inner.target(account, model)?;
        Ok(if t.local { t } else { Target { base_url: self.base.lock().unwrap().clone(), key: Some(self.key.lock().unwrap().clone()), ..t } })
    }
    fn private_mode(&self) -> bool {
        self.inner.private_mode()
    }
}

/// Answers every call, saying `per_day` as the requests its day takes.
struct Says(Mutex<Option<u64>>);

impl Upstream for Says {
    fn chat(&self, _base_url: &str, _key: Option<&str>, _body: &[u8]) -> Result<Reply, Unreachable> {
        let observed = Observed { limit_requests: *self.0.lock().unwrap(), ..Observed::default() };
        let body = json!({"choices": [{"message": {"content": "hi"}}]}).to_string();
        Ok(Reply { status: 200, content_type: "application/json".into(), retry_after: None, observed, body: Box::new(Cursor::new(body.into_bytes())) })
    }
    fn wait(&self, _d: Duration) {}
}

struct Rig {
    g: Gateway,
    accounts: Arc<Typed>,
    says: Arc<Says>,
    pi: String,
    companion: String,
}

fn rig(base: &str, per_day: Option<u64>) -> Rig {
    let tokens = Arc::new(Tokens::in_memory());
    let (pi, companion) = (mint().unwrap(), mint().unwrap());
    tokens.register(&pi, Grant { harness: "pi".into(), private_context: false }).unwrap();
    tokens.register(&companion, Grant { harness: crate::asked::COMPANION.into(), private_context: false }).unwrap();
    let accounts = Arc::new(Typed { inner: Fake { private_mode: false, cloud: Sharing::Share, lane: None }, base: Mutex::new(base.into()), key: Mutex::new("key-1".into()) });
    let says = Arc::new(Says(Mutex::new(per_day)));
    let g = Gateway {
        tokens,
        accounts: accounts.clone(),
        upstream: says.clone(),
        log: Arc::new(CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(),
        health: Default::default(),
        holds: Default::default(),
        ahead: Default::default(),
    };
    Rig { g, accounts, says, pi, companion }
}

fn body() -> serde_json::Value {
    json!({"model": "cloud/gpt-oss-120b", "messages": [{"role": "user", "content": "hi"}]})
}

fn person_asks(r: &Rig) -> u16 {
    answer(&r.g, &request("POST", "/v1/chat/completions", Some(&r.pi), body())).0
}

/// The companion's own call: whether it was kept from the account.
fn companion_kept(r: &Rig) -> bool {
    let mut req = request("POST", "/v1/chat/completions", Some(&r.companion), body());
    req.headers.push((HEADER.into(), BY_ITSELF.into()));
    let (status, text) = answer(&r.g, &req);
    status == 429 && text.contains(KEPT_CODE)
}

#[test]
fn a_typed_in_groq_that_says_a_hundred_a_day_is_tight_from_its_first_answer() {
    let r = rig(GROQ, Some(100));
    assert!(!companion_kept(&r), "nothing is known before the first answer");
    assert_eq!(person_asks(&r), 200);
    assert!(companion_kept(&r), "what the companion starts by itself is not sent there");
    assert_eq!(person_asks(&r), 200, "and what the person asks still is");
}

#[test]
fn a_typed_in_groq_that_says_a_thousand_a_day_is_not_tight() {
    let r = rig(GROQ, Some(1_000));
    assert_eq!(person_asks(&r), 200);
    assert!(!companion_kept(&r));
}

#[test]
fn a_header_on_an_address_that_is_not_a_tiers_changes_nothing() {
    for base in ["https://api.groq.com.example.org/openai/v1", "https://cloud.example/v1", "https://api.groq.com@example.org/openai/v1"] {
        let r = rig(base, Some(100));
        assert_eq!(person_asks(&r), 200);
        assert!(!companion_kept(&r), "{base}");
        assert_eq!(r.g.holds.learned.said("cloud/gpt-oss-120b"), None, "{base}: nothing was learned");
    }
}

#[test]
fn a_tier_whose_row_does_not_say_what_the_header_counts_is_not_read() {
    let r = rig("https://openrouter.ai/api/v1", Some(50));
    assert_eq!(person_asks(&r), 200);
    assert_eq!(r.g.holds.learned.said("cloud/gpt-oss-120b"), None);
}

#[test]
fn a_later_answer_that_says_otherwise_replaces_it_and_a_new_key_forgets_it() {
    let r = rig(GROQ, Some(100));
    person_asks(&r);
    assert!(companion_kept(&r));
    *r.says.0.lock().unwrap() = Some(1_000);
    person_asks(&r);
    assert!(!companion_kept(&r), "the account says 1,000 now: a paid key");
    *r.says.0.lock().unwrap() = Some(100);
    person_asks(&r);
    assert!(companion_kept(&r));
    // A new key: nothing is known of it until it has answered.
    *r.accounts.key.lock().unwrap() = "key-2".into();
    *r.says.0.lock().unwrap() = None;
    assert!(!companion_kept(&r), "a new key is not held to what the old one said");
    assert_eq!(r.g.holds.learned.said("cloud/gpt-oss-120b"), None);
}

#[test]
fn an_answer_that_says_nothing_of_its_day_keeps_what_was_learned() {
    let r = rig(GROQ, Some(100));
    person_asks(&r);
    *r.says.0.lock().unwrap() = None;
    person_asks(&r);
    assert!(companion_kept(&r));
}

#[test]
fn a_header_can_never_send_a_call_to_another_account_or_lift_a_refusal() {
    let r = rig(GROQ, Some(100));
    person_asks(&r);
    // The call the person asks goes where it was routed, tight or not, and the log names that account.
    assert_eq!(person_asks(&r), 200);
    let row = r.g.log.recent().pop().unwrap();
    assert_eq!((row.account.as_str(), row.moved_from), ("cloud", None));
}
