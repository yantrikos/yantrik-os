//! A day said by the account (#2095): a refusal that names a day (Groq's "on tokens per day (TPD):
//! Limit 200000, Used 199500 ... Please try again in 12m3s", OpenAI's the same) is a spent day for
//! every account, also for a key the person typed in, whose limits are not published. It is read
//! here as numbers and times only (nothing else of the body ever becomes a sentence), remembered
//! for `<account>/<model>` and this key for as long as it said (an hour at most), and the call goes
//! the way a day known beforehand goes ([`Gateway::day_gate`], [`Gateway::after_429`]).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::budget::{Daily, Today};
use crate::fit::{answer_asked, estimate};
use crate::health::Clock;
use crate::log::Call;
use crate::policy::{Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;

/// A refusal's wait is not believed above this: the day is never longer.
const MOST_BELIEVED: Duration = Duration::from_secs(24 * 3600);
/// The most a spent day is remembered at a time.
const MOST_KEPT: Duration = Duration::from_secs(3600);
/// How long it is remembered when the refusal named no wait.
const KEPT_UNNAMED: Duration = Duration::from_secs(300);
const MAX_KEPT: usize = 64;
/// The code of the refusal for an account with no credit.
pub const NO_CREDIT: &str = "no_credit";

/// What the day counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    Tokens,
    Requests,
    /// No day at all: the account has no credit left.
    Credit,
}

/// What a refusal says of the day, as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Said {
    pub counted: Counted,
    pub limit: Option<u64>,
    pub used: Option<u64>,
    pub wait: Option<Duration>,
}

/// The number after `label` in `sentence` ("Limit 200000", "Used 1,499,000"): digits only.
fn number_after(sentence: &str, label: &str) -> Option<u64> {
    let after = &sentence[sentence.find(label)? + label.len()..];
    after.chars().take_while(|c| c.is_ascii_digit() || *c == ',').filter(|c| *c != ',').collect::<String>().parse().ok()
}

/// "12m3.456s", "1h2m", "45s", "2d": the time after "try again in", as a sum of numbers and units.
fn wait_in(body: &str) -> Option<Duration> {
    let lower = body.to_ascii_lowercase();
    let mut rest = &lower[lower.find("try again in ")? + "try again in ".len()..];
    let mut ms = 0f64;
    let mut any = false;
    loop {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(n) = digits.parse::<f64>() else { break };
        let after = &rest[digits.len()..];
        let unit: String = after.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        ms += n * match unit.as_str() {
            "d" => 86_400_000.0,
            "h" => 3_600_000.0,
            "m" => 60_000.0,
            "s" => 1_000.0,
            "ms" => 1.0,
            _ => break,
        };
        any = true;
        rest = &after[unit.len()..];
    }
    (any && ms.is_finite() && ms > 0.0).then(|| Duration::from_millis(ms.min(1e12) as u64))
}

/// What a refusal says of the day when it names one; `None` for any other (a minute's limit).
/// `retry_after` is the header's wait, which is read before the words'. A wait above a day is no
/// wait.
pub fn read(body: &str, retry_after: Option<Duration>) -> Option<Said> {
    let (counted, at) = [(Counted::Tokens, "(TPD)"), (Counted::Tokens, "tokens per day"), (Counted::Requests, "(RPD)"), (Counted::Requests, "requests per day")]
        .into_iter()
        .find_map(|(c, m)| Some((c, body.find(m)? + m.len())))?;
    let sentence = body[at..].split(". ").next().unwrap_or("");
    let wait = retry_after.filter(|d| !d.is_zero()).or_else(|| wait_in(body)).filter(|d| *d <= MOST_BELIEVED);
    Some(Said { counted, limit: number_after(sentence, "Limit "), used: number_after(sentence, "Used "), wait })
}

/// Whether a refusal says the account has no credit (not a busy minute, not a day). The code
/// `insufficient_quota` decides alone. The words ("You exceeded your current quota, please check
/// your plan and billing details") are also a busy minute's on Google, so they count only where
/// the answer names no wait, no free-tier metric, no minute and no day.
pub fn no_credit(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    if lower.contains("insufficient_quota") {
        return true;
    }
    let words = ["exceeded your current quota", "insufficient credit", "insufficient balance", "out of credit", "credit balance is too low"].iter().any(|k| lower.contains(k));
    let busy = ["free_tier", "retry in", "try again in", "retry-after", "per minute", "per-minute", "per day", "per-day", "(tpm)", "(rpm)", "(tpd)", "(rpd)"].iter().any(|k| lower.contains(k));
    words && !busy && read(body, None).is_none()
}

/// The words for an account that has no credit.
pub fn no_credit_words(provider: &str) -> String {
    format!("{} says this account has no credit left. Add credit there, or pick another model.", plain_name(provider))
}

/// A count as the person reads it, whole: 200,000.
fn whole(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "Groq" for "Groq (free)": the account's name, for a sentence about it.
fn plain_name(provider: &str) -> &str {
    provider.split(" (").next().unwrap_or(provider).trim()
}

/// A wait as the person reads it, rounded: "about" goes before it. Seconds below a minute, minutes
/// below an hour, then hours.
fn about(d: Duration) -> String {
    let s = d.as_secs().clamp(1, 1 << 40);
    let plural = |n: u64, unit: &str| if n == 1 { format!("{n} {unit}") } else { format!("{n} {unit}s") };
    if s < 60 {
        return plural(s, "second");
    }
    let minutes = (s + 30) / 60;
    if minutes < 60 { plural(minutes, "minute") } else { plural(((s + 1800) / 3600).max(1), "hour") }
}

/// The words for a spent day, the same for every account: "Groq's allowance for today is used up
/// (200,000 tokens). It frees up in about 12 minutes." Each part only where it is known.
pub fn used_up(provider: &str, counted: Counted, limit: Option<u64>, wait: Option<Duration>) -> String {
    let unit = if counted == Counted::Tokens { "tokens" } else { "requests" };
    let mut out = format!("{}'s allowance for today is used up", plain_name(provider));
    if let Some(l) = limit {
        out.push_str(&format!(" ({} {unit})", whole(l)));
    }
    out.push('.');
    if let Some(w) = wait {
        out.push_str(&format!(" It frees up in about {}.", about(w)));
    }
    out
}

/// The words for a minute's limit the gateway did not wait out.
pub fn busy_words(provider: &str, wait: Option<Duration>) -> String {
    let when = wait.map_or("a little while".to_string(), |w| format!("about {}", about(w)));
    format!("{} takes no more requests right now. Try again in {when}.", plain_name(provider))
}

/// A spent day that is remembered: what is left of it and until when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub counted: Counted,
    pub limit: Option<u64>,
    /// Tokens the account said were left; none for a limit of requests.
    pub left: u64,
    /// What is left of the wait the account named; none when it named none.
    pub resets_in: Option<Duration>,
    /// What is left of the time it is remembered for.
    pub kept_for: Duration,
}

impl Standing {
    /// Whether a call of about `need` tokens still fits.
    pub fn takes(&self, need: u64) -> bool {
        self.counted == Counted::Tokens && need <= self.left
    }
}

struct Entry {
    until: Duration,
    /// When the refusal said the day frees up (`until`, but for a wait above an hour); none if it did not.
    frees: Option<Duration>,
    mark: u64,
    /// When it was said: what was left grows from then.
    at: Duration,
    counted: Counted,
    limit: Option<u64>,
    left: u64,
    /// The shell's number of the person's turn the answer was for when it was said: an account
    /// with no credit is tried once for each new turn.
    turn: Option<u64>,
}

/// The spent days refusals have said, by `<account>/<model>`: in memory, bounded, numbers only.
pub struct SaidDays {
    clock: Arc<dyn Clock>,
    days: Mutex<HashMap<String, Entry>>,
    /// The turn of the person each model's latest call belongs to, as the shell numbers it; none
    /// for a call the shell knows no turn of.
    turns: Mutex<HashMap<String, Option<u64>>>,
}

impl SaidDays {
    pub fn new(clock: Arc<dyn Clock>) -> SaidDays {
        SaidDays { clock, days: Mutex::new(HashMap::new()), turns: Mutex::new(HashMap::new()) }
    }

    /// The call now being made on `key` belongs to the person's turn `turn`, when it has one.
    fn begin(&self, key: &str, turn: Option<u64>) {
        if let Ok(mut turns) = self.turns.lock() {
            if turns.len() >= MAX_KEPT && !turns.contains_key(key) {
                turns.clear();
            }
            turns.insert(key.to_string(), turn);
        }
    }

    fn turn_of(&self, key: &str) -> Option<u64> {
        self.turns.lock().ok().and_then(|t| t.get(key).copied()).flatten()
    }

    fn remember(&self, key: &str, mark: u64, said: &Said) {
        let turn = self.turn_of(key);
        let now = self.clock.now();
        let until = now + said.wait.unwrap_or(KEPT_UNNAMED).min(MOST_KEPT);
        let frees = said.wait.map(|w| now + w);
        let left = match (said.counted, said.limit, said.used) {
            (Counted::Tokens, Some(l), Some(u)) => l.saturating_sub(u),
            _ => 0,
        };
        let Ok(mut days) = self.days.lock() else { return };
        days.retain(|_, e| e.until > now);
        if days.len() >= MAX_KEPT && !days.contains_key(key) {
            return;
        }
        days.insert(key.to_string(), Entry { until, frees, mark, at: now, counted: said.counted, limit: said.limit, left, turn });
    }

    /// The day remembered for `key` and this key's `mark`; a different key's is forgotten.
    fn standing(&self, key: &str, mark: u64) -> Option<Standing> {
        let now = self.clock.now();
        let mut days = self.days.lock().ok()?;
        let e = days.get(key)?;
        // No credit is held for the turn it was said to; the first call of a later turn is the one try. Later, not another: two turns
        // open at once would else take turns and knock for ever. A call with no turn opens nothing, and the built-in companion's have
        // none here, so after credit was added its next answer may take until the entry is over ([`KEPT_UNNAMED`]).
        let new_turn = e.counted == Counted::Credit && self.turn_of(key).is_some_and(|t| e.turn.map_or(true, |was| t > was));
        if e.until <= now || e.mark != mark || new_turn {
            days.remove(key);
            return None;
        }
        // What is left grows again as the allowance comes back (the limit over 24 hours), never past the limit.
        let back = e.limit.filter(|_| e.counted == Counted::Tokens).map_or(0, |l| (u128::from(l) * now.saturating_sub(e.at).as_secs() as u128 / 86_400) as u64);
        let left = e.limit.map_or(e.left, |l| e.left.saturating_add(back).min(l));
        Some(Standing { counted: e.counted, limit: e.limit, left, resets_in: e.frees.map(|f| f.saturating_sub(now)), kept_for: e.until - now })
    }

    fn forget(&self, key: &str) {
        if let Ok(mut days) = self.days.lock() {
            days.remove(key);
        }
    }
}

/// What a call needs of the day said to be left: its prompt, and the answer it asked for (a
/// provider counts both), the least of which is not forced as it is for a known day.
fn need_of(body: &Value) -> u64 {
    estimate(body).saturating_add(answer_asked(body).min(crate::day::MIN_ANSWER))
}

/// A stand-in for the key, to tell one key from another: never kept beyond this process.
fn mark_of(target: &Target) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    target.key.hash(&mut h);
    h.finish()
}

impl Gateway {
    fn said_key(target: &Target) -> String {
        format!("{}/{}", target.account, target.model)
    }

    /// The spent day a refusal said for this account's model and key, for an account whose day is
    /// not published (one with a published day is known to the ledger).
    pub(crate) fn said_standing(&self, target: &Target) -> Option<Standing> {
        let st = self.holds.said.standing(&Self::said_key(target), mark_of(target))?;
        // An account whose day is published is known to the ledger; only no credit is said of it.
        (self.accounts.daily(&target.account, &target.model).is_none() || st.counted == Counted::Credit).then_some(st)
    }

    /// Whether the day said for `target` cannot take a call of `need` tokens.
    pub(crate) fn said_blocks(&self, target: &Target, need: u64) -> bool {
        self.said_standing(target).is_some_and(|s| !s.takes(need))
    }

    /// A refusal's words about the day, remembered when they name one. Numbers and times only.
    pub(crate) fn learn_said(&self, target: &Target, retry_after: Option<Duration>, text: &str) {
        let said = match read(text, retry_after) {
            Some(said) => said,
            None if no_credit(text) => Said { counted: Counted::Credit, limit: None, used: None, wait: None },
            None => return,
        };
        tracing::info!(account = %target.account, limit = ?said.limit, used = ?said.used, wait = ?said.wait, "the account said its day is spent");
        self.holds.said.remember(&Self::said_key(target), mark_of(target), &said);
    }

    /// A call went through: a day said to be spent that it needed more than was left of is over.
    pub(crate) fn said_went_through(&self, target: &Target, body: &Value) {
        if self.said_standing(target).is_some_and(|s| !s.takes(need_of(body))) {
            self.holds.said.forget(&Self::said_key(target));
        }
    }

    /// The refusal for a call the said day cannot take.
    pub(crate) fn said_refusal(&self, target: &Target, st: &Standing) -> Refusal {
        if st.counted == Counted::Credit {
            return Refusal::new(429, NO_CREDIT, no_credit_words(&target.provider));
        }
        Refusal::new(429, crate::day::DAY_SPENT, used_up(&target.provider, st.counted, st.limit, st.resets_in))
    }

    /// The call is to a day said to be spent (or an account said to have no credit): the person's
    /// other models on the card, else the refusal, before a byte is sent on. A call that
    /// needs no more than is left goes where it was going.
    pub(crate) fn said_gate(&self, grant: &Grant, target: &Target, body: &Value, call: &mut Call) -> Result<Option<(String, Target)>, Refusal> {
        // Only the person's own turns are new ones, never the companion's calls by itself, and
        // never a call the shell knows no turn of.
        let turn = if call.asked.is_none() { self.accounts.turn_of(crate::interrupt::cancel_handle().as_ref()).map(|(run, _)| run) } else { None };
        self.holds.said.begin(&Self::said_key(target), turn);
        let Some(st) = self.said_standing(target) else { return Ok(None) };
        let need = need_of(body);
        if st.takes(need) {
            return Ok(None);
        }
        // No credit is held for the turn it was said to, and that turn's card was shown when the
        // refusal came: a call held after it is refused plainly, never with a card of its own.
        if st.counted == Counted::Credit {
            return Err(self.said_refusal(target, &st));
        }
        // Never by itself to another model of a key the person typed in: it may cost more. Those
        // go on the card with the others, and are taken at the press ([`Gateway::spent_options`]).
        let today = Today { resets_in: st.resets_in.unwrap_or(st.kept_for), ..Today::default() };
        self.move_on(grant, target, need, body, call, &Daily::default(), &today)
            .map(Some)
            .map_err(|options| self.said_refusal(target, &st).with_options(&options, need, st.resets_in.unwrap_or(st.kept_for).as_secs()))
    }
}
