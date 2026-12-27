//! A minute's tokens, reckoned by the account's own count where it gives one (#2066).
//!
//! The ledger of the minute ([`crate::hold::Holds::until_room`]) waits until the oldest calls are a
//! minute old, which is right for an account that empties and refills at a fixed moment. An
//! account that fills up steadily (Groq: [`Refill::Steady`]) says what is left and when it is full
//! again with every answer, and a free account of 8,000 a minute has room long before the minute
//! is over.
//!
//! What the account said is believed only as far as it can be checked: not past its own reset, not
//! when its numbers make no sense, and never against a refusal, which keeps the last word. A
//! tier that fills steadily waits the shorter of the two reckonings, any other the longer.
//! Numbers only; nothing of what a header said but its numbers is kept.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use yantrik_ml::provider::pool::headers::Observed;

use crate::hold::Holds;
use crate::log::{Call, Paced};
use crate::policy::Target;
use crate::server::Gateway;
use crate::upstream::Reply;

/// The longest reset an answer may name and be believed.
const LONGEST_RESET: Duration = Duration::from_secs(600);
/// How long an account that refused a call it had said "now" to is left to the ledger alone.
const DOUBT: Duration = Duration::from_secs(300);
const MAX_ACCOUNTS: usize = 64;

/// Which reckoning decided a call's wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    /// This gateway's own count of what it sent.
    Ledger,
    /// The account's own count, from its headers.
    Account,
    /// A 429 and the wait it named.
    Refusal,
}

impl Decided {
    pub fn as_str(self) -> &'static str {
        match self {
            Decided::Ledger => "ledger",
            Decided::Account => "account",
            Decided::Refusal => "refusal",
        }
    }
}

/// How long a call waits for room in the minute, what the account said was left, and who decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pace {
    pub wait: Duration,
    /// What the account's count says is there now, when it is believed.
    pub left: Option<u64>,
    pub decided: Decided,
}

/// The newest answer of an account that said what it has left.
struct Said {
    remaining: u64,
    limit: u64,
    reset: Duration,
    /// When the answer came.
    heard: Duration,
    /// When the call it answers was sent: what was sent after it is not in its count.
    began: Duration,
}

/// What each `<account>/<model>` last said, and which of them are not believed for a while.
#[derive(Default)]
pub(crate) struct Heard {
    said: Mutex<HashMap<String, Said>>,
    doubted: Mutex<HashMap<String, Duration>>,
}

impl Heard {
    /// `said` answered a call of `tokens` sent at `began`, at `now`. Kept when it makes sense and is
    /// not older, by the moment its call was sent, than what is kept.
    fn hear(&self, key: &str, began: Duration, tokens: u64, now: Duration, said: &Observed) {
        let (Some(remaining), Some(limit), Some(reset)) = (said.remaining_tokens, said.limit_tokens, said.reset_tokens) else { return };
        let reset = Duration::from_secs_f64(reset);
        if limit == 0 || remaining > limit || reset.is_zero() || reset > LONGEST_RESET || limit < tokens {
            return;
        }
        if self.doubted.lock().is_ok_and(|d| d.get(key).is_some_and(|until| *until > now)) {
            return;
        }
        let Ok(mut all) = self.said.lock() else { return };
        all.retain(|_, s| now.saturating_sub(s.heard) < s.reset);
        if all.get(key).is_some_and(|kept| kept.began > began) || (all.len() >= MAX_ACCOUNTS && !all.contains_key(key)) {
            return;
        }
        all.insert(key.to_string(), Said { remaining, limit, reset, heard: now, began });
    }

    fn forget(&self, key: &str) {
        if let Ok(mut all) = self.said.lock() {
            all.remove(key);
        }
    }

    fn doubt(&self, key: &str, now: Duration) {
        self.forget(key);
        let Ok(mut doubted) = self.doubted.lock() else { return };
        doubted.retain(|_, until| *until > now);
        if doubted.len() < MAX_ACCOUNTS || doubted.contains_key(key) {
            doubted.insert(key.to_string(), now + DOUBT);
        }
    }

    /// The wait for `need` tokens by what `key` last said, with `in_flight` tokens sent after that
    /// answer's call and not counted by an answer yet. `None` when nothing believable is said.
    fn wait(&self, key: &str, now: Duration, need: u64, in_flight: impl Fn(Duration) -> u64, steady: bool) -> Option<(Duration, u64)> {
        let all = self.said.lock().ok()?;
        let said = all.get(key)?;
        let elapsed = now.saturating_sub(said.heard);
        if elapsed >= said.reset {
            return None;
        }
        let (remaining, limit) = (said.remaining as f64, said.limit as f64);
        let (elapsed, reset) = (elapsed.as_secs_f64(), said.reset.as_secs_f64());
        let sent = in_flight(said.began) as f64;
        // From what is left to the limit, evenly over the reset, when the account fills up steadily;
        // nothing before the reset when it refills at a fixed moment.
        let rate = if steady { (limit - remaining) / reset } else { 0.0 };
        let there = remaining + rate * elapsed - sent;
        let left = there.max(0.0) as u64;
        if there >= need as f64 {
            return Some((Duration::ZERO, left));
        }
        let wait = if steady {
            // Never enough, however long: the ledger decides.
            if rate <= 0.0 || (need as f64 + sent) > limit {
                return None;
            }
            (need as f64 + sent - remaining) / rate - elapsed
        } else {
            reset - elapsed
        };
        Some((Duration::from_secs_f64(wait.max(0.0)), left))
    }
}

impl Holds {
    /// The answer (its tokens, from the account's own headers) to call `rid`, sent to `key`. Nothing
    /// is kept for a call this ledger did not count.
    pub fn hear(&self, key: &str, rid: u64, said: &Observed) {
        if let Some((began, tokens)) = self.sent(key, rid) {
            self.heard.hear(key, began, tokens, self.now(), said);
        }
    }

    /// `key` refused a call: what it last said is not believed.
    pub fn unsay(&self, key: &str) {
        self.heard.forget(key);
    }

    /// `key` refused a call its own count had said room for: left to the ledger for five minutes.
    pub fn doubt(&self, key: &str) {
        self.heard.doubt(key, self.now());
    }

    /// How long a call of `need` tokens waits for room in the minute of `key` (`per_minute`): the
    /// ledger's reckoning, and the account's when it said one. A tier that fills `steady`ly waits the
    /// shorter of the two; any other, the longer.
    pub fn pace(&self, key: &str, need: u64, per_minute: u64, steady: bool) -> Pace {
        let ledger = self.until_room(key, need, per_minute);
        let by_ledger = Pace { wait: ledger, left: None, decided: Decided::Ledger };
        let now = self.now();
        let Some((account, left)) = self.heard.wait(key, now, need, |began| self.sent_after(key, began), steady) else { return by_ledger };
        let account_decides = if steady { account < ledger } else { account > ledger };
        if account_decides { Pace { wait: account, left: Some(left), decided: Decided::Account } } else { Pace { left: Some(left), ..by_ledger } }
    }
}

impl Gateway {
    /// What the account's first answer says of its tokens is kept for the next call's wait; a 429
    /// drops it, and doubts the account when its own count had let the call go.
    pub(crate) fn hear_account(&self, target: &Target, reply: &Reply, call: &Call) {
        self.learn_day(target, &reply.observed);
        let key = format!("{}/{}", target.account, target.model);
        match reply.status {
            429 if call.paced.as_ref().is_some_and(|p| p.decided == Decided::Account.as_str()) => {
                tracing::info!(account = %target.account, "the account refused a call its own count had room for; its count is not believed for five minutes");
                self.holds.doubt(&key);
            }
            429 => self.holds.unsay(&key),
            200..=299 => self.holds.hear(&key, call.rid, &reply.observed),
            _ => {}
        }
    }
}

impl Call {
    /// The wait was a 429's own.
    pub(crate) fn refused(&mut self) {
        let left = self.paced.as_ref().and_then(|p| p.left);
        self.paced = Some(Paced { decided: Decided::Refusal.as_str().into(), left });
    }
}
