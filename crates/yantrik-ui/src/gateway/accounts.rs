//! What the gateway asks the shell, answered from the AI accounts catalogue. The key is read at
//! the moment of the call, from the vault or the saved provider, and handed to the gateway alone.

use std::sync::Arc;

use yantrik_gateway::{ModelInfo, Refusal, Sharing, Target};
use yantrik_ml::model_caps::caps_for;

use crate::ai_accounts::{self, account::Account, consent, keys};
use crate::bridge::CompanionBridge;
use crate::wire::settings::ProviderStore;

/// How an account at `api.anthropic.com` is spoken to: the old way until the new one (Claude's own Messages API with its cache, #2110) was
/// measured with a real key. `YANTRIK_CLAUDE_OLD_WAY=0` in the shell's environment turns the new one on. Other accounts never look at it.
const CLAUDE_WAY: yantrik_gateway::Way = yantrik_gateway::Way::ChatCompletions;

pub(super) struct ShellAccounts {
    pub keys: Keys,
}

/// Whether a target carries its key.
pub(super) enum Keys {
    /// Read at the moment of the call, from the vault (through the companion's bridge) or the saved
    /// provider: what the server forwards with.
    Read(Arc<CompanionBridge>),
    /// Never read: only where a call would go, for the chat composer's line ([`super::route_for`]).
    /// The address is the account's own, with any part only the vault holds left as written.
    NotRead,
}

/// Where a call carrying private context to this account goes ([`consent::Consent::sharing_for`]).
pub(crate) fn sharing(account: &Account, consent: &consent::Consent) -> Sharing {
    consent.sharing_for(account)
}

impl ShellAccounts {
    /// The accounts at Anthropic's own address that the person shares with and whose key is within reach, each with the cheapest of its own
    /// models that takes the search tool (an account whose list has none is refused, in words).
    fn claude_search_accounts(&self) -> Vec<Result<Target, Refusal>> {
        let listed = ai_accounts::catalogue();
        ai_accounts::accounts()
            .iter()
            .filter(|a| a.provider_type == "anthropic")
            .map(|a| {
                let models: Vec<String> = listed.models().filter(|m| m.account == a.id).map(|m| m.model.clone()).collect();
                let model = yantrik_gateway::account_search_claude::pick_model(&models).unwrap_or_default();
                let target = yantrik_gateway::Accounts::target(self, &a.id, &model)?;
                if target.sharing != Sharing::Share || target.unasked {
                    return Err(yantrik_gateway::policy::not_shared(&target.provider));
                }
                // Only Anthropic's own address gets the key, and the card says "Claude" whatever the person called the account.
                yantrik_gateway::account_search_claude::as_claude(target)
            })
            .collect()
    }
}

impl yantrik_gateway::Accounts for ShellAccounts {
    fn provider_retry(&self, offer: yantrik_gateway::server::ProviderOffer<'_>) -> Option<bool> {
        crate::wire::harness::host()?.wait_for_model_retry(
            offer.cancel, offer.line, offer.shorten, offer.send_window, offer.connected,
        )
    }

    fn asks_after_a_cut(&self) -> bool {
        true
    }

    /// A call with no answer byte for its threshold: the turn's own line counts it, with Stop and,
    /// when the gateway says the harness will ask again, Try again.
    fn quiet_line(&self, quiet: yantrik_gateway::quiet::QuietCall) -> Option<Box<dyn Send>> {
        let press = quiet.can_retry.then(|| {
            let pressed = quiet.press.clone();
            std::sync::Arc::new(move || {
                pressed.press();
            }) as std::sync::Arc<dyn Fn() + Send + Sync>
        });
        let guard = crate::wire::harness::host()?.quiet_line(&quiet.cancel, quiet.since, press)?;
        Some(Box::new(guard))
    }

    fn turn_of(&self, cancel: Option<&std::sync::Arc<dyn Fn() + Send + Sync>>) -> Option<(u64, u32)> {
        crate::wire::harness::host()?.run_of(cancel?)
    }

    fn answer_cut(&self, cancel: &std::sync::Arc<dyn Fn() + Send + Sync>, pressed: bool) -> bool {
        crate::wire::harness::host().is_some_and(|host| host.answer_cut(cancel, pressed))
    }

    fn note_tool_result(&self, cancel: &std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Some(host) = crate::wire::harness::host() {
            host.note_tool_result(cancel);
        }
    }

    fn model_call(&self, harness: &str, user: Option<&str>, cancel: std::sync::Arc<dyn Fn() + Send + Sync>)
        -> Result<Option<yantrik_gateway::server::ModelCall>, Refusal>
    {
        self.model_call_labelled(harness, user, None, cancel)
    }

    fn model_call_labelled(
        &self,
        harness: &str,
        user: Option<&str>,
        run: Option<u64>,
        cancel: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<yantrik_gateway::server::ModelCall>, Refusal> {
        let Some(host) = crate::wire::harness::host() else { return Ok(None) };
        host.model_call_labelled(harness, user, run, cancel)
            .map(|tracked| tracked.map(|(agent, done)| (agent.0, done)))
            .map_err(|why| Refusal::new(409, "turn_unavailable", why))
    }

    fn goal_words(&self, cancel: &std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn Fn(&str) -> bool + Send>> {
        crate::wire::harness::host()?.goal_words(cancel)
    }

    fn run_in_flight(&self, harness: &str, run: u64) -> bool {
        crate::wire::harness::host().is_some_and(|host| host.run_in_flight(harness, run))
    }

    fn learn_context(&self, account: &str, model: &str, limit: u64) {
        if let Some(a) = ai_accounts::accounts().iter().find(|a| a.id == account) {
            super::windows::learn(account, &a.base_url, model, limit);
        }
    }

    fn learn_minute(&self, account: &str, model: &str, limit: u64) {
        learn_minute(account, model, limit);
    }

    fn stated_context(&self, account: &str, model: &str) -> Option<u64> {
        let accounts = ai_accounts::accounts();
        let a = accounts.iter().find(|a| a.id == account)?;
        let tier = (a.source == ai_accounts::account::Source::Free)
            .then(|| yantrik_ml::provider::pool::tiers::tier(&a.provider_type))
            .flatten();
        yantrik_gateway::Room::of_tier(tier, model).context.or_else(|| {
            ai_accounts::catalogue()
                .find(&ai_accounts::models::gateway_id(account, model))
                .map(|m| u64::from(m.caps.context))
                .filter(|c| *c > 0)
        })
    }

    fn models(&self) -> Vec<ModelInfo> {
        let accounts = ai_accounts::accounts();
        let allowed = consent::load(&consent::path());
        let answers = ai_accounts::forwarded::load(&ai_accounts::forwarded::path());
        ai_accounts::catalogue()
            .models()
            .filter_map(|m| {
                let a = accounts.iter().find(|a| a.id == m.account)?;
                let judged = super::forwards::listed(a, m, &answers);
                Some(ModelInfo {
                    id: m.id.clone(),
                    account: m.account.clone(),
                    name: m.name.clone(),
                    caps: {
                        let mut caps = m.caps.clone();
                        if let Some(window) = super::windows::get(&a.id, &a.base_url, &m.model) {
                            caps.context = window as u32;
                        }
                        caps
                    },
                    local: a.local,
                    forwards: judged.forwards,
                    sharing: judged.sharing.unwrap_or_else(|| sharing(a, &allowed)),
                    unasked: judged.unasked,
                })
            })
            .collect()
    }

    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let accounts = ai_accounts::accounts();
        let a = accounts.iter().find(|a| a.id == account).ok_or_else(|| {
            // A free tier switched Off, or without its key, has left the list: say why, not "no such account".
            ai_accounts::shared::refusal_for_id(account).unwrap_or_else(|| {
                Refusal::new(404, "account_not_found", format!("There is no account `{account}`. Settings → AI & Intelligence lists them."))
            })
        })?;
        // At the moment of the call, from what the card says now: a list that missed a tier being
        // switched Off, or its key removed, must not send words to it.
        if let Some(refused) = ai_accounts::shared::refusal(a) {
            return Err(refused);
        }
        let caps = ai_accounts::catalogue()
            .find(&ai_accounts::models::gateway_id(account, model))
            .map(|m| m.caps.clone())
            .unwrap_or_else(|| caps_for(&a.provider_type, model, None, None));
        let resolved = match &self.keys {
            Keys::Read(bridge) => {
                let saved = ProviderStore::load().entries;
                let vault = |id: &str| ai_accounts::vault_value(bridge, id);
                keys::resolve(a, &saved, &vault).map_err(|why| {
                    let state = crate::vault_unlock::cached_status();
                    missing_key(why, &a.name, crate::vault_unlock::screen_locked(), state.protected && !state.unlocked)
                })?
            }
            Keys::NotRead => keys::Resolved { base_url: a.base_url.clone(), key: None },
        };
        let allowed = consent::load(&consent::path());
        let judged = super::forwards::judge(a, model, &ai_accounts::forwarded::load(&ai_accounts::forwarded::path()));
        Ok(Target {
            account: a.id.clone(),
            model: model.to_string(),
            base_url: resolved.base_url,
            key: resolved.key,
            reasoning: caps.reasoning,
            efforts: caps.efforts,
            local: a.local,
            forwards: judged.forwards,
            sharing: judged.sharing.unwrap_or_else(|| sharing(a, &allowed)),
            unasked: judged.unasked,
            provider: a.name.clone(),
            tight: a.tight(model),
            way: CLAUDE_WAY,
        })
    }

    fn private_mode(&self) -> bool {
        crate::private_mode::is_on()
    }

    /// The account whose own search the shell uses (#2121, step 1): a Groq account (the free row or one typed in) that the person
    /// shares with, and whose key is within reach. Another that costs money for a search is not used in this step.
    fn search_account(&self) -> Result<Target, Refusal> {
        let mut why = None;
        for a in ai_accounts::accounts().iter().filter(|a| a.provider_type == "groq") {
            match self.target(&a.id, yantrik_gateway::account_search::MODEL) {
                // Only Groq's own address gets the key, and the card says "Groq" whatever the person called the account.
                Ok(target) if target.sharing == Sharing::Share && !target.unasked => match yantrik_gateway::account_search::as_groq(target) {
                    Ok(target) => return Ok(target),
                    Err(refusal) => why = Some(refusal),
                },
                Ok(target) => why = Some(yantrik_gateway::policy::not_shared(&target.provider)),
                Err(refusal) => why = Some(refusal),
            }
        }
        Err(why.unwrap_or_else(|| Refusal::new(404, "no_search_account", "No Groq account of yours does a search for this desktop.")))
    }

    /// Every account whose search the shell may use: the Groq one of step 1, and the person's Claude accounts (#2121, step 2), each the
    /// target of its search. The gateway puts the free one first, and the one that costs money only when the person has said so.
    fn search_accounts(&self) -> Vec<Result<Target, Refusal>> {
        let claude = self.claude_search_accounts();
        let groq = self.search_account();
        // A refusal "no Groq account" says nothing when there are Claude accounts to try.
        if claude.is_empty() || groq.is_ok() {
            std::iter::once(groq).chain(claude).collect()
        } else {
            claude
        }
    }

    fn search_consent(&self, account: &str) -> yantrik_gateway::account_search_price::Consent {
        ai_accounts::search_paid::answer(&ai_accounts::search_paid::path(), account)
    }

    fn room(&self, account: &str, model: &str) -> yantrik_gateway::Room {
        room_of(account, model)
    }

    fn daily(&self, account: &str, model: &str) -> yantrik_gateway::budget::Daily {
        use yantrik_gateway::budget::{Daily, DayEnd};
        use yantrik_ml::provider::pool::tiers::{self, Counts, Reset, Scope};
        // Only a free tier publishes what it takes a day. A limit the tier gives each model is
        // counted per model, one the whole account shares per account.
        let accounts = ai_accounts::accounts();
        let Some(tier) = accounts
            .iter()
            .find(|a| a.id == account && a.source == ai_accounts::account::Source::Free)
            .and_then(|a| tiers::tier(&a.provider_type))
        else {
            return Daily::default();
        };
        let (tokens, requests) = (tier.per_day(Counts::Tokens), tier.per_day(Counts::Requests));
        let end = match tokens.or(requests).map(|l| l.reset) {
            Some(Reset::PacificMidnight) => DayEnd::PacificMidnight,
            _ => DayEnd::UtcMidnight,
        };
        let day = day_of(tier, crate::gateway::learned_day(account, model));
        Daily {
            tokens: day.0,
            requests: day.1,
            per_account: [tokens, requests].into_iter().flatten().any(|l| l.scope == Scope::PerAccount),
            end,
        }
    }

    fn offered(&self, account: &str) -> bool {
        // A free tier is offered only while its catalogued limit can carry a conversation (#1588).
        ai_accounts::accounts()
            .iter()
            .find(|a| a.id == account && a.source == ai_accounts::account::Source::Free)
            .and_then(|a| yantrik_ml::provider::pool::tiers::tier(&a.provider_type))
            .is_none_or(|t| t.is_usable())
    }

    fn picked_model(&self, harness: &str) -> Result<String, Refusal> {
        use crate::wire::harness_provider::{starting_model, Unpicked};
        match starting_model(harness) {
            Ok(start) => Ok(start.model().to_string()),
            Err(gone @ Unpicked::Gone { .. }) => Err(Refusal::new(404, "pick_gone", gone.words(harness))),
            Err(Unpicked::TooSmall(words)) => Err(Refusal::new(413, "pick_too_small", words)),
            Err(Unpicked::Nothing(_)) => Err(yantrik_gateway::server::no_pick()),
        }
    }

    /// What the person themselves picked: this mind's stored pick and the default pick. Never what `picked` falls to when nothing is picked
    /// or the pick is too small (the first usable model): a model that searches by itself is sent only on these (#2121).
    fn picked_by_person(&self, harness: &str) -> Vec<String> {
        [crate::picker::remembered_model(harness), crate::picker::default_model()].into_iter().flatten().collect()
    }

    fn address(&self, account: &str) -> Option<String> {
        ai_accounts::accounts().iter().find(|a| a.id == account).map(|a| a.base_url.clone())
    }

    fn private_lane(&self) -> Option<String> {
        let accounts = ai_accounts::accounts();
        consent::lane(&consent::load(&consent::path()), &accounts)
    }

    fn fall_to_lane(&self) -> bool {
        // The setting ("When my account or the network is down, answer from my private model")
        // and its switch arrive with the UI slice of #1304; until then nothing falls.
        false
    }

    fn auto_switch(&self, harness: &str) -> bool {
        super::auto::is_on(harness)
    }

    fn asks_the_person(&self) -> bool {
        true
    }

    fn effort_for(&self, harness: &str, model: &str) -> Option<yantrik_ml::model_caps::Effort> {
        let choice = crate::picker::choice_of(harness);
        (choice.model == model).then(|| yantrik_ml::model_caps::Effort::parse(&choice.effort)).flatten()
    }
}

/// What a turn ends with when the screen was locked under it.
const LOCKED_WORDS: &str = "You locked the screen, so this answer stopped. Unlock and ask again.";

/// The vault is shut since the start and the screen is open: a mind's own call, or mail's, says it to the person like this.
const KEYS_LOCKED_WORDS: &str = "Your keys are locked. Ask something in the chat, or press Unlock on the mind's line, and type your password.";

/// The refusal for an account whose key or address could not be had. A key the vault cannot give
/// is 423 (Locked), so a Mind can tell it from a key that was never entered, which is 503 like
/// an incomplete address.
fn missing_key(why: keys::Missing, name: &str, screen_locked: bool, vault_shut: bool) -> Refusal {
    match why {
        // A lock pressed (or the idle lock) shut the vault under a running turn: say that, not a vault error (#1430).
        keys::Missing::Vault if screen_locked => Refusal::new(423, "vault_locked", LOCKED_WORDS.to_string()),
        keys::Missing::Vault if vault_shut => Refusal::new(423, "vault_locked", KEYS_LOCKED_WORDS.to_string()),
        keys::Missing::Vault => Refusal::new(
            423,
            "vault_locked",
            format!("The key for {name} could not be read from the credential vault. If the vault is locked, unlock it; otherwise enter the key again."),
        ),
        keys::Missing::Key => Refusal::new(503, "key_missing", format!("{name} cannot be used now: {why}.")),
        keys::Missing::Address => Refusal::new(503, "address_incomplete", format!("{name} cannot be used now: {why}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_key_the_vault_could_not_give_is_refused_as_423() {
        let vault = missing_key(keys::Missing::Vault, "Mine", false, false);
        assert_eq!((vault.status, vault.code), (423, "vault_locked"));
        assert!(vault.message.starts_with("The key for Mine could not be read from the credential vault."));
        let shut = missing_key(keys::Missing::Vault, "Mine", false, true);
        assert_eq!((shut.status, shut.code, shut.message.as_str()), (423, "vault_locked", KEYS_LOCKED_WORDS));
        let locked = missing_key(keys::Missing::Vault, "Mine", true, true);
        assert_eq!((locked.status, locked.code), (423, "vault_locked"));
        assert_eq!(locked.message, LOCKED_WORDS, "a lock under a running turn says so");
        for (why, code) in [(keys::Missing::Key, "key_missing"), (keys::Missing::Address, "address_incomplete")] {
            let r = missing_key(why, "Mine", true, true);
            assert_eq!((r.status, r.code), (503, code));
        }
    }

    /// The free row's key and one typed in are the same server's: its minute fills evenly for both. An address that only
    /// looks like it is not, and neither is any other server until somebody has measured it.
    #[test]
    fn a_typed_in_key_comes_back_as_its_server_does() {
        use yantrik_ml::provider::pool::tiers::{Refill, FREE_TIERS};
        let kept = ["groq", "openrouter"].map(String::from).into();
        let row = |id: &str| ai_accounts::account::accounts(&[], FREE_TIERS, &kept, &Default::default()).into_iter().find(|a| a.provider_type == id).unwrap();
        let refill = |a: &ai_accounts::account::Account| room_for(a, "openai/gpt-oss-120b").refill;
        let mut groq = row("groq");
        assert_eq!(refill(&groq), Refill::Steady);
        groq.source = ai_accounts::account::Source::Saved;
        groq.id = "groq-onboarding".into();
        assert_eq!(refill(&groq), Refill::Steady, "typed in on the first run");
        groq.base_url = "https://api.groq.com.example.org/openai/v1".into();
        assert_eq!(refill(&groq), Refill::Fixed);
        assert_eq!(refill(&row("openrouter")), Refill::Fixed);
    }

    /// A paid Groq key in the free row was refused after 100 calls a day.
    #[test]
    fn a_free_rows_day_is_what_the_account_says_when_its_header_counts_it() {
        use yantrik_ml::provider::pool::tiers::tier;
        let (groq, other) = (tier("groq").unwrap(), tier("openrouter").unwrap());
        assert_eq!(day_of(groq, None), (Some(200_000), Some(100)));
        assert_eq!(day_of(groq, Some(14_400)), (None, Some(14_400)), "not the row's plan: its tokens a day are not known");
        assert_eq!(day_of(groq, Some(50)), (Some(200_000), Some(50)));
        assert_eq!(day_of(other, Some(14_400)).1, Some(50), "nobody knows what its header counts");
    }
}

/// A stated minute under this is nonsense (a 0 for "no limit"), and is not taken for one.
pub(crate) const LEAST_MINUTE: u64 = super::windows::MINUTE_FLOOR;

/// The account said how many tokens a minute it takes for `model`.
pub(crate) fn learn_minute(account: &str, model: &str, limit: u64) {
    if let Some(a) = ai_accounts::accounts().iter().find(|a| a.id == account) {
        super::windows::learn_minute(account, &a.base_url, model, limit);
    }
}

/// What `model` of `account` takes in one request. A free tier publishes what it takes a minute, and
/// an account may have said it; the rest is unknown, and a request to it is sent as it is. The one reading both the
/// gateway (to fit a call) and a harness's handoff (to tell it the room) use.
pub(crate) fn room_of(account: &str, model: &str) -> yantrik_gateway::Room {
    let accounts = ai_accounts::accounts();
    // What was learned of an account that was removed, or pointed at another address, is forgotten. Not before the accounts
    // were read, the free ones from the vault too: at every start of the shell the list is empty for a moment, and without the
    // free ones until the vault is open, and everything learned was gone.
    if ai_accounts::read() && crate::wire::free_ai::kept_known() {
        super::windows::keep_only(&accounts.iter().map(|a| (a.id.clone(), a.base_url.clone())).collect::<Vec<_>>());
        crate::gateway::learned_keep_only(&accounts.iter().map(|a| a.id.as_str()).collect::<Vec<_>>());
    }
    accounts.iter().find(|a| a.id == account).map(|a| room_for(a, model)).unwrap_or_default()
}

/// What a free tier's account takes a day, (tokens, requests): its row's, but the requests it said itself when the row says
/// that its header counts the day. One that says more than the row is on another plan (a paid key in the free row says 1,000
/// and more), whose tokens nobody has told us: the row's are left out, and a refusal by the account still says it.
fn day_of(tier: &yantrik_ml::provider::pool::tiers::FreeTier, said: Option<u64>) -> (Option<u64>, Option<u64>) {
    use yantrik_ml::provider::pool::tiers::{Counts, RequestsHeader};
    let row = |counts| tier.per_day(counts).map(|l| l.amount);
    let (tokens, requests) = (row(Counts::Tokens), row(Counts::Requests));
    match said.filter(|_| requests.is_some() && tier.requests_header == RequestsHeader::Day) {
        Some(day) => (tokens.filter(|_| Some(day) <= requests), Some(day)),
        None => (tokens, requests),
    }
}

/// The same, for an account already in hand (pure: what the picker marks "too small" is decided by this).
pub(crate) fn room_for(account: &ai_accounts::account::Account, model: &str) -> yantrik_gateway::Room {
    let tier = (account.source == ai_accounts::account::Source::Free)
        .then(|| yantrik_ml::provider::pool::tiers::tier(&account.provider_type))
        .flatten();
    let mut room = yantrik_gateway::Room::of_tier(tier, model);
    if let Some(window) = super::windows::get(&account.id, &account.base_url, model) {
        room.context = Some(window);
    }
    // What the account said itself stands before what its tier publishes: the same provider sells more.
    if let Some(minute) = super::windows::minute(&account.id, &account.base_url, model) {
        room.per_minute = Some(minute);
    }
    // How a minute comes back is a matter of whose server it is, not of how the key was given: a Groq key somebody typed
    // in waited a whole minute for every third answer (first run on a test machine, 28 December 2026).
    if let Some(tier) = yantrik_ml::provider::pool::tiers::tier_at(&account.base_url) {
        room.refill = tier.minute_refill();
    }
    room
}
