//! `POST /v1/search`: the account's own search for the desktop's shell, never for a mind (#2121).
//!
//! Words in, up to ten results out. The gateway holds the key, the day's count and the time limit; the shell gets back titles, addresses
//! and extracts, outside text as a page is. Every refusal and failure is a sentence of the gateway's own, never the account's text, and
//! never the key. Who may ask is the token's harness: [`SHELL`], which no mind is ever given.

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::account_search::{self as search, Failure};
use crate::account_search_claude as claude;
use crate::account_search_price::{self as price, Consent};
use crate::account_search_http::{watched, Answered, WITHIN};
use crate::http::{write_json, Request};
use crate::log::Call;
use crate::policy::{self, Decision, Refusal, Target};
use crate::server::Gateway;
use crate::tokens::Grant;

/// The harness the desktop's shell holds a gateway token as. No mind is wired under this name: a mind's token names its own harness.
pub const SHELL: &str = "yantrik-shell";
/// One search at a time takes its room: the room is looked at and set aside under it, and nothing slow (the vault) is read under it.
static ROOM: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// What one search weighs in the day, until its real count replaces it (4,400 to 4,700 tokens on the small model, measured).
const NEED_TOKENS: u64 = 5_000;

impl Gateway {
    /// The route: `POST /v1/search`, answered into `out`.
    pub fn search(&self, grant: &Grant, req: &Request, out: &mut impl Write) {
        self.search_within(grant, req, WITHIN, out)
    }

    /// [`Self::search`] with the time the account has (a test shortens it).
    pub fn search_within(&self, grant: &Grant, req: &Request, within: Duration, out: &mut impl Write) {
        let started = Instant::now();
        let mut call = self.search_call(grant);
        let result = self.ask_account(grant, req, within, &mut call);
        match result {
            Ok(hits) => {
                call.status = 200;
                let results: Vec<Value> = hits.iter().map(|h| {
                    let mut item = json!({ "title": h.title, "address": h.address, "extract": h.extract });
                    if let Some(age) = &h.page_age { item["page_age"] = json!(age); }
                    item
                }).collect();
                let mut body = json!({ "results": results });
                if call.cost_cents != 0 { body["cost_cents"] = json!(call.cost_cents); }
                let _ = write_json(out, 200, &body);
            }
            Err(refusal) => {
                call.status = refusal.status;
                call.outcome = refusal.code.to_string();
                let mut body = refusal.body();
                if call.cost_cents != 0 { body["cost_cents"] = json!(call.cost_cents); }
                let _ = write_json(out, refusal.status, &body);
            }
        }
        call.ms = started.elapsed().as_millis() as u64;
        self.settle_day(&call);
        self.log.record(call);
    }

    /// The account a search would go to now and its name ("Groq", "Claude"): one that is shared, whose key is within reach, with room left today.
    /// A free one comes before one that costs money. Claude's, before the person has been asked, is named too: the shell asks on the card.
    /// Nothing is sent. The shell reads it to know which place a search has, and to say it on the card.
    pub fn search_source(&self) -> Option<String> {
        self.search_pick().map(|t| t.provider)
    }

    /// The account whose question of a search that costs money is to be put to the person before the next search: the search that would be
    /// made is that account's, and the person has not answered it yet (#2121, step 2).
    pub fn search_question(&self) -> Option<String> {
        self.search_pick().filter(|t| t.provider == claude::NAME && price::question_due(self.accounts.search_consent(&t.account))).map(|t| t.account)
    }

    /// Whether [`Self::search_question`] has an account.
    pub fn search_asks(&self) -> bool {
        self.search_question().is_some()
    }

    fn search_pick(&self) -> Option<Target> {
        let grant = Grant { harness: SHELL.into(), private_context: true };
        self.search_target(&grant, true).ok()
    }

    fn search_call(&self, grant: &Grant) -> Call {
        Call {
            at: crate::server::now(), rid: crate::log::new_rid(), harness: grant.harness.clone(), account: String::new(), model: search::MODEL.into(),
            effort: None, status: 0, outcome: String::new(), prompt_tokens: 0, completion_tokens: 0, ms: 0, lane_for: None, dropped: Vec::new(),
            waited_ms: 0, asked: None, shrunk: None, counted: None, limit: None, moved_from: None, moved_why: None, moved_via: None, resent_why: None,
            class: None, paced: None, cached_tokens: 0, dropped_thinking: 0, cost_cents: 0,
        }
    }

    /// The account whose search would be used, or why not: the first of those the person shares, whose key is within reach and that has
    /// room today, the free ones before the one that costs money. Finding it reads the key from the vault, which can wait: never under
    /// [`ROOM`]. `paid`: the shell says the person has answered "Only this time" to the question of a search that costs money.
    fn search_target(&self, grant: &Grant, paid: bool) -> Result<Target, Refusal> {
        if self.accounts.private_mode() {
            return Err(policy::paused());
        }
        let mut all = self.accounts.search_accounts();
        all.sort_by_key(|t| t.as_ref().is_ok_and(|t| t.provider == claude::NAME));
        let mut why = None;
        for found in all {
            let tried = found.and_then(|target| self.search_usable(grant, target, paid)).and_then(|target| self.search_room(&target).map(|_| target));
            match tried {
                Ok(target) => return Ok(target),
                Err(refusal) => why = why.or(Some(refusal)),
            }
        }
        Err(why.unwrap_or_else(|| Refusal::new(404, "no_search_account", "No account of yours does a search for this desktop.")))
    }

    fn search_usable(&self, grant: &Grant, mut target: Target, paid: bool) -> Result<Target, Refusal> {
        let claude = target.provider == claude::NAME;
        if !claude {
            target.model = search::MODEL.to_string();
        }
        if policy::decide(grant, &target, false)? != Decision::Send {
            return Err(policy::not_shared(&target.provider));
        }
        if claude {
            if target.model.trim().is_empty() {
                return Err(Refusal::new(404, "no_search_model", "This Claude account has no model that can search."));
            }
            match self.accounts.search_consent(&target.account) {
                Consent::Never => return Err(Refusal::new(403, "search_declined", "You chose the free engines for web search, so Claude is not asked.")),
                Consent::Unasked if !paid => return Err(Refusal::new(403, "search_needs_answer", "A search at Claude costs money, and you have not been asked yet. Nothing was sent.")),
                _ => {}
            }
        }
        if target.key.as_deref().is_none_or(str::is_empty) {
            return Err(Refusal::new(503, "key_missing", format!("{} cannot search now: its key is not within reach.", target.provider)));
        }
        Ok(target)
    }

    /// The day's room of `target`, or why not.
    fn search_room(&self, target: &Target) -> Result<crate::budget::Daily, Refusal> {
        if self.holds.refusing(&target.account).is_some() || self.minute_spent(&target.account, &target.model) {
            return Err(Refusal::new(429, "search_busy", format!("{} is out of room for a moment.", target.provider)));
        }
        let daily = self.accounts.daily(&target.account, &target.model);
        let today = self.today_of(target, &daily);
        if !daily.is_none() && !daily.takes(&today, NEED_TOKENS) {
            return Err(Refusal::new(429, "search_day_spent", format!("{}'s day is spent for search; it frees up in about {}.", target.provider, crate::budget::wait_words(today.resets_in))));
        }
        Ok(daily)
    }

    fn ask_account(&self, grant: &Grant, req: &Request, within: Duration, call: &mut Call) -> Result<Vec<search::Hit>, Refusal> {
        if grant.harness != SHELL {
            return Err(Refusal::new(403, "shell_only", "Only the desktop's own shell asks for this search; a mind does not."));
        }
        let asked = serde_json::from_slice::<Value>(&req.body).ok();
        let words = asked.as_ref().and_then(|b| b["words"].as_str().map(str::to_string));
        let Some(words) = words.filter(|w| search::words_ok(w)) else {
            return Err(Refusal::new(400, "bad_words", "The words to search for must be one line of 1 to 300 characters."));
        };
        // Room and setting it aside are one step: two searches at once cannot both be given the last of the day.
        let changed = || Refusal::new(403, "search_changed", "The search or its account changed. Ask again. Nothing was sent.");
        let answer = asked.as_ref().and_then(|b| b.get("press"))
            .map(|id| id.as_u64().and_then(|id| price::take(id, &words)).ok_or_else(changed)).transpose()?;
        let target = self.search_target(grant, answer.as_ref().is_some_and(|a| a.1))?;
        if let Some((account, once)) = answer {
            if target.provider != claude::NAME || target.account != account {
                return Err(changed());
            }
            match self.accounts.search_consent(&account) {
                Consent::Never => return Err(changed()),
                Consent::Unasked if !once => return Err(changed()),
                _ => {}
            }
        }
        let target = {
            let _one_at_a_time = ROOM.lock().unwrap_or_else(|e| e.into_inner());
            let daily = self.search_room(&target)?;
            call.account = target.account.clone();
            if !daily.is_none() {
                self.holds.day.reserve(call.rid, &daily.key(&target.account, &target.model), daily.end, NEED_TOKENS, false);
            }
            self.holds.sent(&format!("{}/{}", target.account, target.model), call.rid);
            target
        };
        let is_claude = target.provider == claude::NAME;
        let body = if is_claude { claude::request_body(&words, &target.model) } else { search::request_body(&words) }.to_string();
        call.model = target.model.clone();
        // Private mode, or a shell that has stopped waiting, ends the request at the account (as a chat's is ended).
        let answered = watched(&|| self.accounts.private_mode(), || {
            if is_claude {
                self.upstream.search_native(&target.base_url, target.key.as_deref(), body.as_bytes(), within, search::MOST_BYTES)
            } else {
                self.upstream.search(&target.base_url, target.key.as_deref(), body.as_bytes(), within, search::MOST_BYTES)
            }
        });
        let who = target.provider.clone();
        let answered = answered.map_err(|u| match u.code {
            "cancelled" => Refusal::new(503, "search_stopped", format!("The search was stopped; the words may already have reached {who}.")),
            "timed_out" => Refusal::new(504, "search_timed_out", format!("{who} did not answer the search in time.")),
            "too_big" => Refusal::new(502, "search_too_big", format!("{who}'s answer to the search was larger than is read.")),
            _ => Refusal::new(502, "search_unreachable", format!("{who} could not be reached for the search.")),
        })?;
        if is_claude {
            return self.claude_result(&target, answered, call);
        }
        let Answered { status, body, retry_after } = answered;
        match status {
            200..=299 => {}
            401 | 403 => return Err(Refusal::new(502, "search_key_refused", format!("{who} did not accept its key for the search."))),
            429 => {
                // The account rests for the time Groq names (or a short while): the next search goes to the engines at once.
                self.holds.refuse(&target.account, retry_after);
                return Err(Refusal::new(429, "search_busy", format!("{who} says its limit is reached for now.")));
            }
            _ => return Err(Refusal::new(502, "search_failed", format!("{who} could not run the search."))),
        }
        if let Some(tokens) = search::tokens_used(&body) {
            call.prompt_tokens = tokens;
        }
        search::parse(&body).map_err(|why| match why {
            Failure::Unreadable => Refusal::new(502, "search_unreadable", format!("{who}'s answer to the search could not be read.")),
            Failure::NoResults => Refusal::new(502, "search_no_results", format!("{who} gave no search results.")),
        })
    }
}
