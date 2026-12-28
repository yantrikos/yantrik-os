//! "What runs on what", on screen: the map at the top of Settings → AI & Intelligence, the line
//! under "Answering" in the Minds panel, each harness row's "Runs on", and the line under the chat
//! composer. All of them come from one `runs_on::resolve`, so they cannot disagree.
//!
//! Published whenever the minds change (wire::harness::publish) and whenever the companion's own
//! address is resolved again (wire::ai_status::refresh), and whenever the pick changes in the
//! picker: a mind on the gateway runs on the pick (picker::wire).

use std::sync::Mutex;

use crate::runs_on::{self, GatewayFact, MindFact, RunsOn};
use crate::App;
use yantrik_ui_slint::{InUseRow, RunsOnRow};

/// The addresses of the providers saved in Settings, kept up to date by push_providers_to_ui, so
/// the Providers list can tell what is in use but not saved without reading the file again.
static SAVED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// What every mind runs on, right now.
pub(crate) fn current() -> Vec<RunsOn> {
    resolve_all(false)
}

/// [`current`] with every file it reads read now, not kept: for what decides (whether a window's
/// text may go to an online provider without asking). Draws use [`current`].
pub(crate) fn current_fresh() -> Vec<RunsOn> {
    resolve_all(true)
}

fn resolve_all(fresh: bool) -> Vec<RunsOn> {
    let host = super::harness::host();
    let entries: Vec<(yantrik_harness::Entry, Option<String>)> = host
        .as_ref()
        .map(|h| h.list().into_iter().map(|e| { let announced = h.announced_detail(&e.id); (e, announced) }).collect())
        .unwrap_or_default();
    let minds = mind_facts(entries, |id, detail| {
        if crate::forward_question::pending(id) {
            return Some(GatewayFact::Refused { code: "not_asked_yet".into(), message: crate::forward_question::FIRST.into() });
        }
        gateway_fact(id, detail, fresh)
    });
    let companion = super::ai_status::companion();
    runs_on::resolve(&minds, companion.as_ref())
}

/// The host's rows as facts. Each row comes with what its mind announced, apart from the listed
/// line (#1915): the listing shows the shell's model line in place of the Mind's own
/// "yantrik-gateway:picked", and a rule that reads the label cannot tell a Mind on the gateway from
/// one moved off it, so it took every Mind as off the gateway and the line said nothing. The check
/// reads what the Mind sent; a Mind off the gateway is also said by its own words, not the label.
fn mind_facts(entries: Vec<(yantrik_harness::Entry, Option<String>)>, gateway_of: impl Fn(&str, Option<&str>) -> Option<GatewayFact>) -> Vec<MindFact> {
    entries
        .into_iter()
        .map(|(e, announced)| {
            let judged = crate::provider_handoff::detail_to_judge(&e.id, announced, e.detail.clone());
            let gateway = gateway_of(&e.id, judged.as_deref());
            let detail = if gateway.is_none() && !e.builtin { judged } else { e.detail };
            MindFact { gateway, id: e.id, name: e.name, detail, answering: e.active, builtin: e.builtin }
        })
        .collect()
}

/// For a mind wired to this desktop's gateway (its handoff marker names the gateway, and its own
/// config still points there): the model that answers it, as `answering` resolves it over the model
/// that config asks for — `picked`, or one set there since.
/// `None` for a mind with its own provider, or whose config was pointed elsewhere after the marker.
fn gateway_fact(harness: &str, detail: Option<&str>, fresh: bool) -> Option<GatewayFact> {
    gateway_fact_at(&super::harness_provider::home_dir(), harness, detail, fresh)
}

fn gateway_fact_at(home: &std::path::Path, harness: &str, detail: Option<&str>, fresh: bool) -> Option<GatewayFact> {
    let home = home.to_path_buf();
    let marker = if fresh { crate::provider_handoff::marker(&home, harness)? } else { crate::provider_handoff::marker_shown(&home, harness)? };
    if marker.provider_id != crate::provider_handoff::GATEWAY_ID || !crate::provider_handoff::still_on_gateway(harness, detail) {
        return None;
    }
    let adapter = crate::provider_handoff::adapter_for(harness)?;
    if fresh {
        adapter.asks_gateway_for_fresh(&home)?;
    } else {
        adapter.asks_gateway_for(&home)?;
    }
    let answer = if fresh { crate::answering::answering_fresh(harness) } else { crate::answering::answering(harness) };
    Some(match answer {
        Ok(answer) => {
            let account = crate::ai_accounts::accounts().into_iter().find(|a| a.id == answer.account_id);
            let (base_url, provider_kind) = account.map(|a| (a.base_url, a.provider_type)).unwrap_or_default();
            GatewayFact::Sends { account: answer.account.clone(), base_url, provider_kind, model: answer.model, lane: answer.lane }
        }
        Err(r) if r.message == yantrik_gateway::server::NO_PICK => no_pick(harness, fresh),
        Err(r) => GatewayFact::Refused { code: r.code.to_string(), message: r.message },
    })
}

/// Nothing is picked and nothing is usable: because sharing is off for every account, when that
/// is the cause and the mind sends private context (the Lens then says so), else just that.
fn no_pick(harness: &str, fresh: bool) -> GatewayFact {
    let sends_private = crate::provider_handoff::adapter_for(harness).map(|a| a.private_context()).unwrap_or(true);
    let path = crate::ai_accounts::consent::path();
    let consent = if fresh { crate::ai_accounts::consent::load(&path) } else { crate::ai_accounts::consent::load_shown(&path) };
    if sends_private && crate::ai_accounts::consent::off_for_every_account(&crate::ai_accounts::catalogue(), &crate::ai_accounts::accounts(), &consent, crate::private_mode::is_on()) {
        GatewayFact::NoneShared
    } else {
        GatewayFact::NoPick
    }
}

/// The saved providers changed: remember their addresses and show the lists again.
pub(crate) fn set_saved(ui: &App, urls: Vec<String>) {
    *SAVED.lock().unwrap_or_else(|e| e.into_inner()) = urls;
    publish(ui);
}

/// The Minds rows' line, in the map's plain words: "Runs on Ollama Cloud · deepseek-v4.1-flash".
/// Empty for a mind that is not attached, which says nothing about itself. The exact line is the
/// row's Details ([`row_details`]).
pub(crate) fn row_line(rows: &[RunsOn], id: &str) -> String {
    rows.iter().find(|r| r.id == id && !r.builtin).map(|r| format!("Runs on {}", r.plain_runs_on())).unwrap_or_default()
}

/// The exact facts behind [`row_line`], for the row's collapsed Details.
pub(crate) fn row_details(rows: &[RunsOn], id: &str) -> String {
    rows.iter().find(|r| r.id == id && !r.builtin).map(|r| r.details()).unwrap_or_default()
}

pub(crate) fn publish(ui: &App) {
    let rows = current();
    let answering = rows
        .iter()
        .find(|r| r.answering)
        .map(|r| r.plain_answering())
        .unwrap_or_default();
    ui.set_runs_on_summary(runs_on::summary(&rows).into());
    ui.set_runs_on_answering(answering.into());
    // The chat composer's line: where words typed to the answering mind go, or "" when that is
    // not known (the composer then says nothing rather than guess).
    let destination = rows
        .iter()
        .find(|r| r.answering)
        .map(|r| {
            if let Some(line) = crate::forward_question::destination_line(&r.id) { return line; }
            let exact = r.destination();
            // "Offline" while the machine has no network and the model is not here or at home.
            yantrik_offline::composer_line(&exact, &crate::assistant_words::destination_line(&exact), yantrik_offline::is_offline())
        })
        .unwrap_or_default();
    // No mind is set up: nothing is sent anywhere, and the composer says so instead of "Not known where ... sends your words"
    // (#1989). Only then: with one set up the destination is what is known of it, or nothing.
    let destination = yantrik_say::no_mind::composer_destination(super::ai_status::mind_now(), &destination);
    if ui.get_lens_destination() != destination.as_str() {
        ui.set_lens_destination(destination.into());
    }
    let model: Vec<RunsOnRow> = rows
        .iter()
        .map(|r| RunsOnRow {
            name: r.name.as_str().into(),
            state: r.state().into(),
            answering: r.answering,
            runs_on: r.plain_runs_on().into(),
            source: r.plain_source().into(),
            details: r.details().into(),
        })
        .collect();
    if let Some(m) = crate::models::changed(ui.get_runs_on_rows(), model) {
        ui.set_runs_on_rows(m);
    }

    let saved = SAVED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let companion = super::ai_status::companion();
    let in_use: Vec<InUseRow> = runs_on::in_use_not_saved(&rows, companion.as_ref(), &saved)
        .into_iter()
        .map(|u| InUseRow {
            label: u.label.into(),
            used_by: format!("Used by {}", u.used_by.join(", ")).into(),
            where_set: u.where_set.into(),
            models: u.models.join(", ").into(),
            preset: u.preset.into(),
            base_url: u.base_url.into(),
            model: u.model.into(),
        })
        .collect();
    if let Some(m) = crate::models::changed(ui.get_in_use_providers(), in_use) {
        ui.set_in_use_providers(m);
    }
}

#[cfg(test)]
mod fresh_tests {
    use super::*;

    /// A marker rewritten to name the gateway with the same length and the same modified time:
    /// what is drawn may still say "its own provider"; what decides must see the gateway (#1615).
    #[test]
    fn the_decision_reads_a_marker_rewritten_with_the_same_length_and_time_and_the_draw_may_not() {
        let home = std::env::temp_dir().join(format!("runs-on-fresh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".config/yantrik/handoff")).unwrap();
        let text = |id: &str| format!(r#"{{"provider_id":"{id}","provider_name":"N","model":"m","at":"t","files":[]}}"#);
        let gateway = crate::provider_handoff::GATEWAY_ID;
        let other = format!("{}z", &gateway[..gateway.len() - 1]);
        let marker = crate::provider_handoff::marker_path(&home, "pi");
        std::fs::write(home.join(".config/yantrik/pi.json"), r#"{"provider":"yantrik","model":"picked"}"#).unwrap();
        std::fs::write(&marker, text(&other)).unwrap();
        let first = std::fs::metadata(&marker).unwrap().modified().unwrap();
        assert!(gateway_fact_at(&home, "pi", None, false).is_none(), "drawn as its own provider");
        std::fs::write(&marker, text(gateway)).unwrap();
        std::fs::File::options().write(true).open(&marker).unwrap().set_modified(first).unwrap();
        assert!(gateway_fact_at(&home, "pi", None, true).is_some(), "the decision sees the gateway");
        let _ = std::fs::remove_dir_all(&home);
    }
}

/// #1915: "Not known where Yantrik sends your words" for the Mind, though the desktop knew.
#[cfg(test)]
mod mind_line_tests {
    use super::*;

    /// The Mind as the host lists it: its detail is the shell's line ("Yantrik Mind · qwen3.8:27b"),
    /// never what it sent; what it sent travels beside it, as `Host::announced_detail` gives it.
    fn listed(announced: Option<&str>) -> Vec<(yantrik_harness::Entry, Option<String>)> {
        let entry = yantrik_harness::Entry {
            id: "mind".into(),
            name: "Yantrik Mind".into(),
            detail: Some("Yantrik Mind \u{b7} qwen3.8:27b".into()),
            builtin: false,
            active: true,
            capabilities: Default::default(),
            pid: None,
            shared: false,
            takes_turns: true,
            says_id: "mind".into(),
        };
        vec![(entry, announced.map(String::from))]
    }

    /// The gateway's own answer for the account that answers (an input fact), behind the real
    /// marker rule `still_on_gateway`, which is what `gateway_fact_at` asks of the detail.
    fn gateway(id: &str, detail: Option<&str>) -> Option<GatewayFact> {
        crate::provider_handoff::still_on_gateway(id, detail).then(|| GatewayFact::Sends {
            account: "AIG".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            provider_kind: "ollama".into(),
            model: "qwen3.8:27b".into(),
            lane: false,
        })
    }

    fn said(announced: Option<&str>) -> (String, crate::ask_window_card::Model) {
        let minds = mind_facts(listed(announced), gateway);
        let rows = runs_on::resolve(&minds, None);
        let destination = rows[0].destination();
        (crate::assistant_words::destination_line(&destination), crate::ask_window_card::classify(&destination))
    }

    #[test]
    fn the_mind_on_the_gateway_is_answered_online_by_its_account_whatever_the_listing_says() {
        let (line, model) = said(Some("yantrik-gateway:picked"));
        assert_eq!(line, "Answered online by AIG");
        assert_eq!(model, crate::ask_window_card::Model::Online("AIG".into()));
    }

    #[test]
    fn a_mind_that_said_nothing_stands_on_its_marker() {
        assert_eq!(said(None).0, "Answered online by AIG");
    }

    #[test]
    fn a_mind_moved_to_another_provider_is_said_by_its_own_words_not_the_gateways_or_the_label() {
        let (line, model) = said(Some("ollama-cloud:deepseek-v4.1-flash"));
        assert_eq!(line, "Answered online by Ollama Cloud");
        assert_eq!(model, crate::ask_window_card::Model::Online("Ollama Cloud".into()));
    }

    /// Unknown counts as online where a window's text is decided: no line is never "local".
    #[test]
    fn an_unknown_destination_is_online_for_the_decision() {
        assert_eq!(crate::assistant_words::destination_line(""), "");
        assert_eq!(crate::ask_window_card::classify(""), crate::ask_window_card::Model::Online("your model".into()));
    }
}
