//! Settings → AI & Intelligence → AI accounts: the catalogue drawn (components/ai_accounts_card.slint).
//! What each row says is made here, from the catalogue, the accounts and the consent file; no key
//! is ever read for it.

use std::sync::Arc;

use slint::{ComponentHandle, ModelRc, VecModel};

use crate::ai_accounts::{self, account::{Account, Source}, consent::{self, Consent, Sharing}, models::Listing, store::Catalogue};
use crate::app_context::AppContext;
use crate::ai_accounts::forwarded;
use crate::gateway::forwards;
use yantrik_gateway::{account_search_claude::is_claude, account_search_price::Consent as SearchConsent};
use crate::ai_accounts::search_paid;
use crate::{AiAccountRow, AiAccountsState, App, AutoSwitchRow};

/// One row, as words.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    /// The provider the logo goes by: the catalogue's `provider_type` while the account's base URL is the preset's own host, else "custom" (`ai_accounts::marks`, #1745). Never the account's own id or name.
    pub provider: String,
    pub name: String,
    pub summary: String,
    pub state: &'static str,
    pub detail: String,
    pub local: bool,
    pub passes_on: bool,
    pub known_proxy: bool,
    /// The person's choice as the gateway applies it: "share", "lane" or "off".
    pub sharing: &'static str,
    /// "Let your Minds that use Yantrik models share what they know about you with OpenAI".
    pub share_words: String,
    /// What happens now, in one plain sentence.
    pub private_words: String,
    /// The choices are for an online account or for just the forwarding models of a local one.
    pub switchable: bool,
    /// Share is among them: not a free tier that may train on what it is sent.
    pub offers_share: bool,
    /// A local account: the model it would keep personal things on, as the private lane
    /// (`<account>/<model>`), or "" when it has none listed.
    pub lane_model: String,
    /// It is the private lane now.
    pub is_lane: bool,
}

/// Where the private lane is: "on this computer" only when its address is this machine
/// (loopback); any other local address is "on your network".
fn lane_place(accounts: &[Account], lane_id: &str) -> &'static str {
    let on_this_machine = accounts
        .iter()
        .find(|a| lane_id.starts_with(&format!("{}/", a.id)))
        .is_some_and(|a| crate::runs_on::identity::is_loopback(&a.base_url));
    if on_this_machine { "on this computer" } else { "on your network" }
}

/// The saved account the built-in companion calls directly, if any. With the companion on Yantrik
/// models (companion-models.json) it goes through the gateway like any other Mind; otherwise it
/// talks to its saved primary provider itself. Forwarding permission applies on both paths.
pub fn companion_direct_account(accounts: &[Account]) -> Option<String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/root"));
    if crate::provider_handoff::companion::companion_on_gateway_shown(&home) {
        return None;
    }
    let store = crate::wire::settings::ProviderStore::load();
    direct_account_id(accounts, store.primary().map(|p| p.id.as_str()))
}

/// The account made from the saved primary entry, found by the entry's id: saved names repeat.
fn direct_account_id(accounts: &[Account], primary_entry: Option<&str>) -> Option<String> {
    let entry = primary_entry?;
    accounts.iter().find(|a| a.entry.as_deref() == Some(entry)).map(|a| a.id.clone())
}

/// The private lane, in words: "Your private model: Ollama · qwen…, on this computer.".
pub fn lane_words(catalogue: &Catalogue, accounts: &[Account], consent: &Consent) -> String {
    match consent::lane(consent, accounts) {
        Some(id) => {
            let account = accounts.iter().find(|a| id.starts_with(&format!("{}/", a.id))).map(|a| a.name.clone()).unwrap_or_default();
            let model = catalogue.find(&id).map(|m| m.name.clone()).unwrap_or_else(|| id.split_once('/').map(|(_, m)| m.to_string()).unwrap_or_default());
            format!("Your private model: {account} · {model}, {}.", lane_place(accounts, &id))
        }
        None => "Using your private model needs one set up: add Ollama or another model on this computer or your network, then choose it below.".into(),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The card's summary and rows.
/// `direct` is the account the built-in companion calls itself ([`companion_direct_account`]).
pub fn rows(catalogue: &Catalogue, accounts: &[Account], consent: &Consent, direct: Option<&str>) -> (String, Vec<Row>) {
    let mut out = Vec::new();
    let answers = forwarded::load(&forwarded::path());
    let lane = consent::lane(consent, accounts);
    for a in accounts {
        let listed = catalogue.accounts.iter().find(|m| m.account == a.id);
        let models = listed.map(|m| m.models.as_slice()).unwrap_or_default();
        let thinks = models.iter().filter(|m| m.caps.thinks()).count();
        let sees = models.iter().filter(|m| m.caps.vision).count();
        let mut summary = plural(models.len(), "model", "models");
        if thinks > 0 {
            summary.push_str(&format!(" · {}", plural(thinks, "thinks", "think")));
        }
        if sees > 0 {
            summary.push_str(&format!(" · {}", plural(sees, "sees images", "see images")));
        }
        let (state, detail) = match listed.map(|m| &m.listing) {
            _ if a.local && answers.unreadable => ("failed", forwarded::UNREADABLE.into()),
            None if a.id == "@companion-config" => {
                summary = "1 model".into();
                ("ready", yantrik_invisible::shown_text(&a.saved_model).chars().take(56).collect())
            }
            Some(Listing::Provider) => ("ready", format!("Listed by {} itself.", a.name)),
            Some(Listing::Curated) => ("ready", "It has no model list of its own; these are the ones its documentation names.".to_string()),
            Some(Listing::Failed(why)) => ("failed", format!("Its models could not be listed: {why}")),
            Some(Listing::Pending) | None => ("pending", "Not listed yet.".to_string()),
        };
        // A tight free account says what that means for the companion, in the tier's own number.
        let detail = match ai_accounts::tight::words(a) {
            Some(tight) => format!("{detail} {tight}"),
            None => detail,
        };
        let sharing = crate::gateway::sharing(a, consent);
        let known_proxy = forwards::judge(a, "", &Default::default()).forwards;
        let passes_on = known_proxy || answers.marked_passing_on(&a.id) || answers.review.contains(&a.id);
        let elsewhere = a.local && (passes_on || forwards::judge(a, &a.saved_model, &answers).forwards
            || models.iter().any(|m| forwards::listed(a, m, &answers).forwards));
        let answer = answers.answer(&a.id, &a.base_url);
        let private_words = if elsewhere {
            let what = match answer {
                None => "Yantrik asks you first.",
                Some(Sharing::Share) => "Your minds can send what they know about you.",
                Some(Sharing::Lane) if lane.is_some() => "Your minds use your private model.",
                Some(Sharing::Lane) => "Choose a private model below to send messages.",
                Some(Sharing::Off) => "Your private information stays here.",
            };
            format!("Models that run elsewhere \u{00b7} {what}")
        } else if a.local {
            "On this computer or your network.".to_string()
        } else {
            // The choice binds the calls that cross the gateway: Minds that use Yantrik models.
            // The built-in companion on a saved primary talks to that provider directly.
            let choice = match sharing {
                Sharing::Share => format!("Requests from your Minds that use Yantrik models go to {} with what they know about you.", a.name),
                Sharing::Lane if lane.is_some() => format!(
                    "Requests from your Minds that use Yantrik models to {} go to your private model {} instead.",
                    a.name,
                    lane.as_deref().map_or("on your network", |l| lane_place(accounts, l))
                ),
                Sharing::Lane => format!(
                    "Requests from your Minds that use Yantrik models to {} are refused: no private model on this computer or your network is set up yet.",
                    a.name
                ),
                Sharing::Off => format!("Requests from your Minds that use Yantrik models to {} are not sent.", a.name),
            };
            if direct == Some(a.id.as_str()) {
                format!("The built-in companion talks to {} directly; this choice applies to your other Minds that use Yantrik models. {choice}", a.name)
            } else {
                choice
            }
        };
        let lane_model = if a.local {
            models.iter().filter(|m| !forwards::listed(a, m, &answers).forwards)
                .min_by_key(|m| m.model != a.saved_model).map(|m| m.id.clone()).unwrap_or_default()
        } else {
            String::new()
        };
        out.push(Row {
            id: a.id.clone(),
            provider: crate::ai_accounts::marks::provider_for_marks(&a.provider_type, &a.base_url),
            name: a.name.clone(),
            summary,
            state,
            detail,
            local: a.local,
            passes_on,
            known_proxy,
            sharing: if elsewhere { answer.map_or("unasked", |s| s.as_str()) } else { sharing.as_str() },
            share_words: if elsewhere { "Share with models that run elsewhere".into() } else { format!("Let your Minds that use Yantrik models share what they know about you with {}", a.name) },
            private_words,
            switchable: (elsewhere && !answers.unreadable) || !a.local,
            offers_share: (elsewhere || !a.local) && !a.trains_on_prompts,
            is_lane: a.local && lane.as_deref().is_some_and(|l| l.starts_with(&format!("{}/", a.id))),
            lane_model,
        });
    }
    let total = catalogue.models().count() + accounts.iter().filter(|a| a.id == "@companion-config").count();
    let summary = if answers.unreadable {
        forwarded::UNREADABLE.to_string()
    } else {
        format!("{} \u{00b7} {}", plural(accounts.len(), "account", "accounts"), plural(total, "model", "models"))
    };
    (summary, out)
}

thread_local! {
    // Keep addresses on this side of the interface. Consent belongs to the row shown.
    static SHOWN: std::cell::RefCell<Vec<Account>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn settings_accounts() -> Vec<Account> {
    let mut accounts = ai_accounts::accounts();
    accounts.extend(crate::direct::configured());
    accounts
}

fn shown(id: &str) -> Option<Account> {
    let a = SHOWN.with(|s| s.borrow().iter().find(|a| a.id == id).cloned())?;
    settings_accounts().into_iter().find(|b| b.id == id && b.base_url == a.base_url && b.entry == a.entry)
}

pub(crate) fn render(ui: &App) {
    let accounts = settings_accounts();
    let direct = companion_direct_account(&accounts);
    let consent = ai_accounts::consent::load_shown(&ai_accounts::consent::path());
    let (summary, rows) = rows(&ai_accounts::catalogue(), &accounts, &consent, direct.as_deref());
    let g = ui.global::<AiAccountsState>();
    let unreadable = forwarded::load(&forwarded::path()).unreadable;
    g.set_unreadable(unreadable && ai_accounts::read());
    if !unreadable { g.set_confirming_reset(false); }
    let items: Vec<AiAccountRow> = rows
        .into_iter()
        .map(|r| AiAccountRow {
            search_choice: if accounts.iter().any(|a| a.id == r.id && is_claude(&a.base_url)) {
                match search_paid::answer(&search_paid::path(), &r.id) {
                    SearchConsent::Always => "always",
                    SearchConsent::Never => "never",
                    SearchConsent::Unasked => "ask",
                }
            } else { "" }.into(),
            sharing: if !r.local && r.sharing == "off" && consent.default.is_none() && !consent.sharing.contains_key(&r.id) {
                "unasked".into()
            } else {
                r.sharing.into()
            },
            id: r.id.into(),
            provider: r.provider.into(),
            name: r.name.into(),
            summary: r.summary.into(),
            state: r.state.into(),
            detail: r.detail.into(),
            local: r.local,
            passes_on: r.passes_on,
            known_proxy: r.known_proxy,
            share_words: r.share_words.into(),
            private_words: r.private_words.into(),
            switchable: r.switchable,
            offers_share: r.offers_share,
            lane_model: r.lane_model.into(),
            is_lane: r.is_lane,
        })
        .collect();
    SHOWN.with(|s| s.replace(accounts));
    g.set_rows(ModelRc::new(VecModel::from(items)));
    let minds: Vec<(String, String)> = crate::picker::minds_on_gateway();
    let auto: Vec<AutoSwitchRow> = crate::gateway::auto::rows(&minds).into_iter().map(|(mind, name, on)| AutoSwitchRow { mind: mind.into(), name: name.into(), on }).collect();
    g.set_auto_switch(ModelRc::new(VecModel::from(auto)));
    g.set_summary(summary.into());
    g.set_lane(lane_words(&ai_accounts::catalogue(), &ai_accounts::accounts(), &ai_accounts::consent::load_shown(&ai_accounts::consent::path())).into());
}

pub fn wire(ui: &App, ctx: &AppContext) {
    let bridge: Arc<_> = ctx.bridge.clone();
    let g = ui.global::<AiAccountsState>();
    let weak = ui.as_weak();
    let b = bridge.clone();
    ai_accounts::on_change(move || {
        crate::direct::refresh(&b);
        let weak = weak.clone();
        let _ = crate::timer_census::post(concat!(file!(), ":", line!()), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<AiAccountsState>().set_refreshing(false);
                // The catalogue is what `picked` resolves against: an account added, removed or
                // listed again can change where a mind on the gateway sends its words.
                crate::wire::runs_on_card::publish(&ui);
                render(&ui);
            }
        });
    });
    let weak = ui.as_weak();
    let b = bridge.clone();
    g.on_set_search_choice({
        let weak = ui.as_weak();
        move |id, choice| {
            let Some(ui) = weak.upgrade() else { return };
            if crate::session_lock::lock_asked_or_up() || crate::vault_unlock::screen_locked() { return; }
            let Some(account) = shown(id.as_str()).filter(|a| is_claude(&a.base_url)) else { return };
            // A charge can only be enabled on the priced card.
            let consent = match choice.as_str() {
                "ask" => SearchConsent::Unasked,
                "never" => SearchConsent::Never,
                _ => return,
            };
            let saved = search_paid::set_answer(&search_paid::path(), &account.id, consent);
            ui.global::<AiAccountsState>().set_search_error(if saved.is_ok() { "" } else { "Could not save the search choice." }.into());
            crate::gateway::search::look_up();
            render(&ui);
        }
    });
    g.on_refresh(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<AiAccountsState>().set_refreshing(true);
        }
        ai_accounts::refresh(b.clone());
    });
    let weak = ui.as_weak();
    let b = bridge.clone();
    g.on_start_again(move || {
        let Some(ui) = weak.upgrade() else { return };
        let g = ui.global::<AiAccountsState>();
        if !g.get_confirming_reset() || !ai_accounts::read() { return; }
        g.set_confirming_reset(false);
        if crate::session_lock::lock_asked_or_up() || crate::vault_unlock::screen_locked() { return; }
        let review = settings_accounts().into_iter().filter(|a| a.local).map(|a| a.id).collect();
        let note = match forwarded::start_again(&forwarded::path(), review) {
            Ok(name) => format!("Old answers kept as {name}. Home servers are marked for review. Turn off forwarding for servers you trust to keep requests here."),
            Err(e) => {
                tracing::warn!(error = %e, "could not reset sharing");
                "Could not start again. Check the file and its permissions.".into()
            }
        };
        g.set_reset_note(note.into());
        crate::direct::refresh(&b);
        super::ai_status::refresh(&ui, &super::settings::ProviderStore::load());
        crate::default_mind::settle_soon();
        crate::wire::runs_on_card::publish(&ui);
        render(&ui);
    });
    let weak = ui.as_weak();
    let b = bridge.clone();
    g.on_passes_on(move |id, on| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(a) = shown(&id) else { return };
        if !a.local || forwards::judge(&a, "", &Default::default()).forwards { return; }
        if let Err(e) = forwarded::set_passes_on(&forwarded::path(), &a.id, on) {
            tracing::warn!(error = %e, "the server choice was not saved");
        }
        crate::direct::refresh(&b);
        super::harness_provider::protect_assignments();
        super::ai_status::refresh(&ui, &super::settings::ProviderStore::load());
        crate::default_mind::settle_soon();
        crate::wire::runs_on_card::publish(&ui);
        render(&ui);
    });
    let weak = ui.as_weak();
    let b = bridge.clone();
    g.on_set_sharing(move |id, choice| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(sharing) = Sharing::parse(&choice) else { return };
        let Some(a) = shown(&id) else { return };
        if a.trains_on_prompts && sharing == Sharing::Share { return; }
        let result = if a.local {
            let answers = forwarded::load(&forwarded::path());
            if !forwards::judge(&a, &a.saved_model, &answers).forwards
                && !ai_accounts::catalogue().models().any(|m| m.account == a.id && forwards::listed(&a, m, &answers).forwards) { return; }
            forwarded::set_answer(&forwarded::path(), &a.id, &a.base_url, sharing)
        } else {
            consent::set(&consent::path(), &a.id, sharing)
        };
        if a.local {
            crate::direct::refresh(&b);
            super::ai_status::refresh(&ui, &super::settings::ProviderStore::load());
        }
        if let Err(e) = result {
            tracing::warn!(error = %e, "the private-context choice was not saved");
        }
        // The row of a default Mind that could not answer sends the person here.
        crate::default_mind::settle_soon();
        // A mind on the gateway may now be refused, or sent again: the composer's line says so.
        crate::wire::runs_on_card::publish(&ui);
        render(&ui);
    });
    let weak = ui.as_weak();
    g.on_set_auto_switch(move |mind, on| {
        crate::gateway::auto::set(&mind, on);
        if let Some(ui) = weak.upgrade() {
            render(&ui);
        }
    });
    let weak = ui.as_weak();
    let b = bridge.clone();
    g.on_use_as_lane(move |model| {
        let Some(ui) = weak.upgrade() else { return };
        let local = forwards::lane_ok(&model, &ai_accounts::accounts());
        if local {
            if let Err(e) = consent::set_lane(&consent::path(), Some(&model)) {
                tracing::warn!(error = %e, "the private lane was not saved");
            }
            crate::direct::refresh(&b);
            crate::default_mind::settle_soon();
        }
        crate::wire::runs_on_card::publish(&ui);
        render(&ui);
    });
    render(ui);
    ai_accounts::refresh(bridge);
}

/// The same rows as `describe shell` publishes them under `ai_accounts`: what the card shows, so
/// an agent (or a test drive) can read Settings → AI & Intelligence → AI accounts without the
/// screen. Names, counts and the sharing choice; no key, no address.
pub fn describe(catalogue: &Catalogue, accounts: &[Account], consent: &Consent, direct: Option<&str>) -> serde_json::Value {
    let (summary, rows) = rows(catalogue, accounts, consent, direct);
    serde_json::json!({
        "summary": summary,
        "accounts": rows.iter().map(|r| serde_json::json!({
            "id": r.id,
            "name": r.name,
            "models": r.summary,
            "state": r.state,
            "detail": r.detail,
            "local": r.local,
            "sharing": r.sharing,
            "private": r.private_words,
            "private_lane": r.is_lane,
        })).collect::<Vec<_>>(),
    })
}

/// [`describe`] from what is known now.
pub fn for_describe() -> serde_json::Value {
    let accounts = settings_accounts();
    let direct = companion_direct_account(&accounts);
    let mut out = describe(&ai_accounts::catalogue(), &accounts, &ai_accounts::consent::load_shown(&ai_accounts::consent::path()), direct.as_deref());
    // What each account has been sent today against its daily limits, so Settings and a mind can
    // say so before a request fails (the gateway's ledger; counts only).
    if let Some(list) = out["accounts"].as_array_mut() {
        for entry in list {
            let (Some(id), Some(name)) = (entry["id"].as_str().map(str::to_string), entry["name"].as_str().map(str::to_string)) else { continue };
            let today = crate::gateway::today_words(&id, &name);
            if !today.is_empty() {
                entry["today"] = serde_json::json!(today);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_accounts::account::{KeyRef, Source};
    use crate::ai_accounts::models::{build, AccountModels};

    fn account(id: &str, local: bool, trains: bool) -> Account {
        Account {
            id: id.into(),
            name: id.into(),
            provider_type: "openai".into(),
            // A local account has a local address: sharing for it follows the address (#1530).
            base_url: if local { "http://127.0.0.1:11434/v1" } else { "https://api.openai.com/v1" }.into(),
            key: KeyRef::None,
            entry: None,
            local,
            source: Source::Saved,
            trains_on_prompts: trains,
            saved_model: String::new(),
        }
    }

    #[test]
    fn each_account_says_its_models_what_they_can_do_and_whether_private_context_may_go() {
        let a = account("openai", false, false);
        let listed = vec![
            crate::wire::provider_models::ListedModel { id: "o4-mini".into(), name: "o4-mini".into(), size_bytes: 0, remote: false, native: false },
            crate::wire::provider_models::ListedModel { id: "gpt-4o".into(), name: "gpt-4o".into(), size_bytes: 0, remote: false, native: false },
        ];
        let failed = account("broken", false, true);
        let catalogue = Catalogue {
            accounts: vec![
                build(&a, &[], Some(Ok(listed))),
                AccountModels { endpoint: String::new(), ollama: false, remembered: Default::default(), account: "broken".into(), name: "broken".into(), listing: Listing::Failed("The key was refused.".into()), away: false, models: vec![] },
            ],
            at: 0,
        };
        let home = account("home", true, false);
        let (summary, drawn) = rows(&catalogue, &[a, failed, home], &Consent::default(), None);
        assert_eq!(summary, "3 accounts · 2 models");
        assert_eq!(drawn[0].summary, "2 models · 1 thinks · 1 sees images");
        assert_eq!(drawn[0].state, "ready");
        assert_eq!(drawn[0].sharing, "off", "nothing is shared until the person says so");
        assert_eq!(drawn[0].private_words, "Requests from your Minds that use Yantrik models to openai are not sent.");
        assert_eq!(drawn[0].share_words, "Let your Minds that use Yantrik models share what they know about you with openai");
        assert_eq!(drawn[1].state, "failed");
        assert!(drawn[1].detail.contains("refused"));
        assert!(!drawn[1].offers_share && drawn[1].switchable, "a free tier that may train: keep on this computer, or don't share");
        assert!(drawn[0].offers_share && !drawn[2].switchable);
        assert_eq!(drawn[2].sharing, "share");
        assert!(drawn[2].local && drawn[2].private_words == "On this computer or your network.", "a local account says where it is, and nothing more");
        let consent = Consent { sharing: [("openai".to_string(), Sharing::Share)].into_iter().collect(), ..Consent::default() };
        let (_, shared) = rows(&catalogue, &[account("openai", false, false)], &consent, None);
        assert_eq!((shared[0].sharing, shared[0].private_words.as_str()), ("share", "Requests from your Minds that use Yantrik models go to openai with what they know about you."));
        let consent = Consent { sharing: [("openai".to_string(), Sharing::Lane)].into_iter().collect(), ..Consent::default() };
        let (_, laned) = rows(&catalogue, &[account("openai", false, false)], &consent, None);
        assert!(laned[0].private_words.contains("no private model on this computer or your network is set up"), "a lane chosen with none set up says so");
    }

    #[test]
    fn ask_once_renamed_ollama_models_are_never_lane_choices() {
        let _home = crate::test_home::Home::new("lane_listing");
        let mut a = account("desk", true, false);
        a.base_url = "http://127.0.0.1:11434/v1".into();
        a.provider_type = "ollama".into();
        a.saved_model = "renamed".into();
        for field in ["remote_host", "remote_model"] {
            let list = crate::wire::provider_models::parse_models(&format!(
                r#"{{"models":[{{"name":"renamed","{field}":"upstream"}},{{"name":"here","{field}":""}}]}}"#
            )).unwrap();
            let catalogue = Catalogue { accounts: vec![build(&a, &[], Some(Ok(list)))], at: 0 };
            ai_accounts::set_listing_for_test(vec![a.clone()], catalogue.clone());
            let (_, drawn) = rows(&catalogue, std::slice::from_ref(&a), &Consent::default(), None);
            assert_eq!(drawn[0].lane_model, "desk/here");
            assert!(drawn[0].switchable && drawn[0].private_words.contains("elsewhere"));
        }
        ai_accounts::set_listing_for_test(vec![], Default::default());
    }

    #[test]
    fn a_local_account_can_be_made_the_private_lane_and_the_card_says_so() {
        let _home = crate::test_home::Home::new("lane_listing");
        let mut home = account("ollama", true, false);
        home.base_url = "http://127.0.0.1:11434/v1".into();
        home.saved_model = "qwen3:8b".into();
        let listed = vec![crate::wire::provider_models::ListedModel { id: "qwen3:8b".into(), name: "qwen3:8b".into(), size_bytes: 0, remote: false, native: true }];
        let catalogue = Catalogue { accounts: vec![build(&home, &[], Some(Ok(listed)))], at: 0 };
        ai_accounts::set_listing_for_test(vec![home.clone()], catalogue.clone());
        let none = Consent::default();
        let (_, drawn) = rows(&catalogue, std::slice::from_ref(&home), &none, None);
        assert_eq!(drawn[0].lane_model, "ollama/qwen3:8b");
        assert!(!drawn[0].is_lane);
        assert!(lane_words(&catalogue, std::slice::from_ref(&home), &none).starts_with("Using your private model needs one set up"));
        let lane = Consent { lane: Some("ollama/qwen3:8b".into()), ..Consent::default() };
        let (_, drawn) = rows(&catalogue, std::slice::from_ref(&home), &lane, None);
        assert!(drawn[0].is_lane);
        assert_eq!(lane_words(&catalogue, std::slice::from_ref(&home), &lane), "Your private model: ollama · qwen3:8b, on this computer.");
        ai_accounts::set_listing_for_test(vec![], Default::default());
    }

    #[test]
    fn describe_shell_reads_the_card_and_never_a_key_or_an_address() {
        let mut a = account("openai", false, false);
        a.key = crate::ai_accounts::account::KeyRef::Saved { entry: "p1".into() };
        let listed = vec![crate::wire::provider_models::ListedModel { id: "o4-mini".into(), name: "o4-mini".into(), size_bytes: 0, remote: false, native: false }];
        let catalogue = Catalogue { accounts: vec![build(&a, &[], Some(Ok(listed)))], at: 0 };
        let v = describe(&catalogue, std::slice::from_ref(&a), &Consent::default(), None);
        assert_eq!(v["summary"], "1 account · 1 model");
        assert_eq!(v["accounts"][0]["id"], "openai");
        assert_eq!(v["accounts"][0]["sharing"], "off");
        assert_eq!(v["accounts"][0]["state"], "ready");
        let text = v.to_string();
        assert!(!text.contains("api.openai.com") && !text.contains("p1"), "{text}");
    }

    fn lane_fixture(base_url: &str) -> (Catalogue, Vec<Account>) {
        let mut home = account("ollama", true, false);
        home.base_url = base_url.into();
        home.saved_model = "qwen3:8b".into();
        let listed = vec![crate::wire::provider_models::ListedModel { id: "qwen3:8b".into(), name: "qwen3:8b".into(), size_bytes: 0, remote: false, native: true }];
        let catalogue = Catalogue { accounts: vec![build(&home, &[], Some(Ok(listed)))], at: 0 };
        (catalogue, vec![home, account("openai", false, false)])
    }

    fn lane_consent() -> Consent {
        Consent {
            lane: Some("ollama/qwen3:8b".into()),
            sharing: [("openai".to_string(), Sharing::Lane)].into_iter().collect(),
            ..Consent::default()
        }
    }

    #[test]
    fn the_lane_is_on_this_computer_only_when_its_address_is_this_machine() {
        let _home = crate::test_home::Home::new("lane_listing");
        // Loopback is this computer; a private-network address is "your network", not "this computer".
        for (url, place) in [
            ("http://127.0.0.1:11434/v1", "on this computer"),
            ("http://localhost:11434/v1", "on this computer"),
            ("http://192.168.1.5:11434/v1", "on your network"),
            ("http://10.0.0.7:11434/v1", "on your network"),
            ("http://gpu-box.local:11434/v1", "on your network"),
        ] {
            let (catalogue, accounts) = lane_fixture(url);
            ai_accounts::set_listing_for_test(accounts.clone(), catalogue.clone());
            let words = lane_words(&catalogue, &accounts, &lane_consent());
            assert_eq!(words, format!("Your private model: ollama · qwen3:8b, {place}."), "{url}");
            let (_, drawn) = rows(&catalogue, &accounts, &lane_consent(), None);
            assert_eq!(
                drawn[1].private_words,
                format!("Requests from your Minds that use Yantrik models to openai go to your private model {place} instead."),
                "{url}"
            );
            assert!(!drawn[1].private_words.contains("Personal things stay"), "{url}");
        }
        ai_accounts::set_listing_for_test(vec![], Default::default());
    }

    #[test]
    fn the_sharing_lines_speak_of_minds_on_yantrik_models_only() {
        let (catalogue, accounts) = lane_fixture("http://127.0.0.1:11434/v1");
        let (_, drawn) = rows(&catalogue, &accounts, &Consent::default(), None);
        assert_eq!(drawn[1].private_words, "Requests from your Minds that use Yantrik models to openai are not sent.");
        let no_lane = Consent { sharing: [("openai".to_string(), Sharing::Lane)].into_iter().collect(), ..Consent::default() };
        let (_, drawn) = rows(&catalogue, &accounts, &no_lane, None);
        assert!(
            drawn[1].private_words.starts_with("Requests from your Minds that use Yantrik models to openai are refused"),
            "{}",
            drawn[1].private_words
        );
    }

    #[test]
    fn an_account_the_companion_talks_to_directly_says_so_plainly() {
        let _home = crate::test_home::Home::new("lane_listing");
        let (catalogue, accounts) = lane_fixture("http://127.0.0.1:11434/v1");
        ai_accounts::set_listing_for_test(accounts.clone(), catalogue.clone());
        for consent in [Consent::default(), lane_consent()] {
            let (_, other) = rows(&catalogue, &accounts, &consent, None);
            assert!(!other[1].private_words.contains("talks to"), "no direct primary: {}", other[1].private_words);
            let (_, direct) = rows(&catalogue, &accounts, &consent, Some("openai"));
            assert!(
                direct[1].private_words.starts_with("The built-in companion talks to openai directly; this choice applies to your other Minds that use Yantrik models."),
                "{}",
                direct[1].private_words
            );
            assert!(direct[0].private_words == other[0].private_words, "only the companion's own account says it");
        }
        ai_accounts::set_listing_for_test(vec![], Default::default());
    }

    #[test]
    fn the_direct_companion_line_lands_on_the_entry_it_is_about_even_when_names_repeat() {
        use crate::wire::settings::ProviderStoreEntry;
        let entry = |id: &str, primary: bool| ProviderStoreEntry {
            id: id.into(),
            name: "OpenAI".into(),
            provider_type: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key: Some("k".into()),
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "bearer".into(),
            is_primary: primary,
            is_fallback: false,
            model: String::new(),
        };
        // Two saved entries with one name; the second is the companion's primary.
        let accounts = crate::ai_accounts::account::accounts(&[entry("first", false), entry("second", true)], &[], &Default::default(), &Default::default());
        assert_eq!((accounts[0].id.as_str(), accounts[1].id.as_str()), ("openai", "openai-2"));
        let direct = direct_account_id(&accounts, Some("second"));
        assert_eq!(direct.as_deref(), Some("openai-2"));
        assert_eq!(direct_account_id(&accounts, Some("first")).as_deref(), Some("openai"));
        assert_eq!(direct_account_id(&accounts, Some("gone")), None);
        assert_eq!(direct_account_id(&accounts, None), None);
        let (_, drawn) = rows(&Catalogue { accounts: vec![], at: 0 }, &accounts, &Consent::default(), direct.as_deref());
        assert!(!drawn[0].private_words.contains("talks to"), "{}", drawn[0].private_words);
        assert!(drawn[1].private_words.starts_with("The built-in companion talks to OpenAI directly;"), "{}", drawn[1].private_words);
    }

    #[test]
    fn a_tight_free_account_says_what_that_means_for_the_companion_and_another_does_not() {
        let kept: std::collections::BTreeSet<String> = ["openrouter".to_string()].into();
        let free = crate::ai_accounts::account::accounts(&[], yantrik_ml::provider::pool::tiers::FREE_TIERS, &kept, &Default::default());
        let of = |tier: &str| free.iter().find(|a| a.provider_type == tier).cloned().unwrap_or_else(|| panic!("{tier} is not listed"));
        let (_, drawn) = rows(&Catalogue { accounts: vec![], at: 0 }, &[of("openrouter"), of("kilo")], &Consent::default(), None);
        assert!(
            drawn[0].detail.ends_with("It allows 50 requests a day, so the companion uses it only for what you ask and does not learn from conversations or think by itself on it."),
            "{}",
            drawn[0].detail
        );
        assert!(!drawn[1].detail.contains("only for what you ask"), "{}", drawn[1].detail);
    }
}
