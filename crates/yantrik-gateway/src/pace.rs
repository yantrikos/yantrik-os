//! A minute's tokens, reckoned by the account's own count where it gives one (#2066).
//!
//! The ledger of the minute ([`crate::hold::Holds::until_room`]) waits until the oldest calls are a
//! minute old, which is right for an account that empties and refills at a fixed moment. An
//! account that fills up steadily (Groq: [`Refill::Steady`]) says what is left and when it is full
//! again with every answer, and a free account of 8,000 a minute has room long before the minute
//! is over.
//!
//! What the account said is believed only as far as it can be checked: not past its own reset, not
//! when its numbers make no sense, never against a refusal, which keeps the last word, and only of a
//! tier that fills steadily. Its own count then decides, whether it is less than the ledger's or more: the ledger knows
//! nothing of a request sent before its minute was known, or from another machine with the same key. It never waits longer
//! than a minute. Any other tier waits by the ledger.
//!
//! A call is counted in the same step in which it is found to have room ([`Holds::take`]), so two that
//! waited together do not both go for the room of one.
//!
//! Numbers only; nothing of what a header said but its numbers is kept.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use yantrik_ml::provider::pool::headers::Observed;
use yantrik_ml::provider::pool::tiers::Refill;

use crate::hold::{Holds, MINUTE};
use crate::log::{Call, Paced};
use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;
use crate::upstream::Reply;
use crate::wait::Sat;

/// The longest reset an answer may name and be believed: a minute's tokens that come back evenly are all there after a minute.
const LONGEST_RESET: Duration = Duration::from_secs(61);
/// How long an account that refused a call it had said "now" to is left to the ledger alone.
const DOUBT: Duration = Duration::from_secs(300);
const MAX_ACCOUNTS: usize = 64;
/// The room an account holds for an answer when a call comes, beside the call itself, and gives back when the answer is
/// shorter. Measured with a free Groq key on 28 December 2026: 225 to 232 tokens, whatever length was allowed, sometimes more.
/// A call that just fitted without it was refused.
pub(crate) const ANSWER_HELD: u64 = 256;

/// Which reckoning decided a call's wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decided {
    /// This gateway's own count of what it sent.
    Ledger,
    /// The account's own count, from its headers.
    Account,
    /// A 429 and the wait it named.
    Refusal,
    /// Nobody: the call had waited as long as one may, and went without room.
    Budget,
}

impl Decided {
    pub fn as_str(self) -> &'static str {
        match self {
            Decided::Ledger => "ledger",
            Decided::Account => "account",
            Decided::Refusal => "refusal",
            Decided::Budget => "budget",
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
    rid: u64,
}

impl Said {
    /// For a minute after the answer, or until its own reset. Past the reset everything is there again, less what was sent
    /// since: that is when the count is worth most, and the ledger still holds the whole last minute.
    fn believed_at(&self, now: Duration) -> bool {
        now.saturating_sub(self.heard) < self.reset.max(MINUTE)
    }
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
    fn hear(&self, key: &str, rid: u64, began: Duration, tokens: u64, now: Duration, said: &Observed) {
        let (Some(remaining), Some(limit), Some(reset)) = (said.remaining_tokens, said.limit_tokens, said.reset_tokens) else { return };
        let reset = Duration::from_secs_f64(reset);
        if limit == 0 || remaining > limit || reset.is_zero() || reset > LONGEST_RESET || limit < tokens {
            return;
        }
        if self.doubted.lock().is_ok_and(|d| d.get(key).is_some_and(|until| *until > now)) {
            return;
        }
        let Ok(mut all) = self.said.lock() else { return };
        all.retain(|_, s| s.believed_at(now));
        if all.get(key).is_some_and(|kept| kept.began > began) || (all.len() >= MAX_ACCOUNTS && !all.contains_key(key)) {
            return;
        }
        all.insert(key.to_string(), Said { remaining, limit, reset, heard: now, began, rid });
    }

    /// The answer to call `rid` is over. What the account said when it began had room for a short answer in it: a longer one
    /// took more, and what came from the cache is given back.
    pub(crate) fn settle(&self, key: &str, rid: u64, cached: u64, completion: u64) {
        let Ok(mut all) = self.said.lock() else { return };
        let Some(said) = all.get_mut(key).filter(|s| s.rid == rid && s.remaining < s.limit) else { return };
        let missing = (said.limit - said.remaining) as f64;
        let left = said.remaining.saturating_add(cached).saturating_sub(completion.saturating_sub(ANSWER_HELD)).min(said.limit - 1);
        // It comes back as fast as before, so the time to a full minute goes with what is missing.
        said.reset = said.reset.mul_f64((said.limit - left) as f64 / missing);
        said.remaining = left;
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

    /// The wait for `need` tokens by what `key` last said, for an account that fills up steadily, with
    /// `in_flight` tokens sent after that answer's call and not counted by an answer yet. `None` when
    /// nothing believable is said.
    fn wait(&self, key: &str, now: Duration, need: u64, in_flight: impl Fn(Duration) -> u64) -> Option<(Duration, u64)> {
        let all = self.said.lock().ok()?;
        let said = all.get(key)?;
        if !said.believed_at(now) {
            return None;
        }
        // No more comes back once it is full.
        let elapsed = now.saturating_sub(said.heard).min(said.reset);
        let (remaining, limit) = (said.remaining as f64, said.limit as f64);
        let (elapsed, reset) = (elapsed.as_secs_f64(), said.reset.as_secs_f64());
        let sent = in_flight(said.began) as f64;
        // From what is left to the limit, evenly over the reset.
        let rate = (limit - remaining) / reset;
        let there = remaining + rate * elapsed - sent;
        let left = there.max(0.0) as u64;
        if there >= need as f64 {
            return Some((Duration::ZERO, left));
        }
        // Never enough, however long: the ledger decides.
        if rate <= 0.0 || (need as f64 + sent) > limit {
            return None;
        }
        let wait = (need as f64 + sent - remaining) / rate - elapsed;
        Some((Duration::from_secs_f64(wait.max(0.0)), left))
    }
}

impl Holds {
    /// The answer (its tokens, from the account's own headers) to call `rid`, sent to `key`. Nothing
    /// is kept for a call this ledger did not count.
    pub fn hear(&self, key: &str, rid: u64, said: &Observed) {
        if let Some((began, tokens)) = self.sent(key, rid) {
            self.heard.hear(key, rid, began, tokens, self.now(), said);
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
    /// ledger's reckoning, or the account's own when its tier fills `steady`ly and it said one that is believed.
    pub fn pace(&self, key: &str, need: u64, per_minute: u64, steady: bool) -> Pace {
        let by_ledger = Pace { wait: self.until_room(key, need, per_minute), left: None, decided: Decided::Ledger };
        if !steady {
            return by_ledger;
        }
        let need = need.saturating_add(ANSWER_HELD).min(per_minute.max(need));
        let Some((account, left)) = self.heard.wait(key, self.now(), need, |began| self.sent_after(key, began)) else { return by_ledger };
        Pace { wait: account.min(MINUTE), left: Some(left), decided: Decided::Account }
    }
}

impl Holds {
    /// Call `rid` of `need` tokens takes its room in the minute of `key`, if there is some now: it is counted
    /// before any other call can look. Otherwise the wait is said and nothing is counted.
    pub(crate) fn take(&self, key: &str, rid: u64, need: u64, per_minute: u64, steady: bool) -> Pace {
        let _one_at_a_time = self.taking.lock();
        let pace = self.pace(key, need, per_minute, steady);
        if pace.wait.is_zero() {
            self.spend(key, rid, need);
        }
        pace
    }
}

impl Gateway {
    /// Call `call` of `need` tokens gets its room in the minute of `key`: it waits, is routed again as every
    /// resend is, looks again, and is counted in the step that finds the room. When the budget of one call
    /// ([`crate::wait::BUDGET`]) is used up, or a wait would pass it, the call is counted and goes as it is. One
    /// that is stopped meanwhile, or whose account changed, was never sent and is not counted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn room_in_the_minute(&self, grant: &Grant, asked: &str, target: &Target, key: &str, need: u64, per_minute: u64, steady: bool, call: &mut Call) -> Result<(), Refusal> {
        let mut waited = Duration::ZERO;
        let mut left = None;
        loop {
            let pace = self.holds.take(key, call.rid, need, per_minute, steady);
            tracing::info!(account = %target.account, wait_ms = pace.wait.as_millis() as u64, left = ?pace.left, decided = pace.decided.as_str(), "a call's wait for room in the minute");
            // What was left when the call came, and the reckoning that let it go.
            if waited.is_zero() {
                left = pace.left;
            }
            call.paced = Some(Paced { decided: pace.decided.as_str().into(), left });
            if pace.wait.is_zero() {
                return Ok(());
            }
            match self.sit_out_minute(pace.wait, &mut waited, per_minute, &target.provider, call) {
                Sat::Out => {
                    self.resolve_again(grant, asked, target)?;
                }
                Sat::Stopped => return Err(crate::wait::stopped()),
                Sat::NoTime => {
                    call.paced = Some(Paced { decided: Decided::Budget.as_str().into(), left });
                    self.holds.spend(key, call.rid, need);
                    return Ok(());
                }
            }
        }
    }

    /// The minute an account says it has, with every good answer, is its minute from then on: a key somebody typed in has
    /// no row of ours, and without a limit nothing is reckoned at all. Only of a server whose headers were measured
    /// ([`Refill::Steady`]), never less than the call it answered was, and told only when it is another number.
    fn learn_minute(&self, target: &Target, key: &str, call: &Call, said: &Observed) {
        let room = self.accounts.room(&target.account, &target.model);
        let Some((_, tokens)) = self.holds.sent(key, call.rid) else { return };
        if let Some(limit) = said.limit_tokens.filter(|n| *n > 0 && *n >= tokens && room.refill == Refill::Steady && room.per_minute != Some(*n)) {
            self.accounts.learn_minute(&target.account, &target.model, limit);
        }
    }

    /// Whether a refusal says itself that there were tokens enough for `call`, or that its requests are used up.
    pub(crate) fn had_the_tokens(&self, key: &str, call: &Call, said: &Observed) -> bool {
        let Some((_, tokens)) = self.holds.sent(key, call.rid) else { return false };
        said.remaining_requests == Some(0) || said.remaining_tokens.is_some_and(|left| left >= tokens)
    }

    /// What the account's first answer says of its tokens is kept for the next call's wait; a 429
    /// drops it, and doubts the account when its own count had let the call go.
    pub(crate) fn hear_account(&self, target: &Target, reply: &Reply, call: &Call) {
        self.learn_day(target, &reply.observed);
        let key = format!("{}/{}", target.account, target.model);
        match reply.status {
            // Refused for its requests (Groq takes ten a minute), not for its tokens: what it said of those holds, and this
            // call took none.
            429 if self.had_the_tokens(&key, call, &reply.observed) => self.holds.correct(&key, call.rid, 0),
            // Refused by a little, and told when: that is no reason to doubt it. Refused again after that wait is
            // ([`Self::wait_out_429`]), and so is a refusal that names none.
            429 if reply.retry_after.is_none() && call.paced.as_ref().is_some_and(|p| p.decided == Decided::Account.as_str()) => {
                tracing::info!(account = %target.account, "the account refused a call its own count had room for; its count is not believed for five minutes");
                self.holds.doubt(&key);
            }
            429 => self.holds.unsay(&key),
            200..=299 => {
                self.learn_minute(target, &key, call, &reply.observed);
                self.holds.hear(&key, call.rid, &reply.observed);
            }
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
