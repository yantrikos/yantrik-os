use super::menu::model_rows;
use super::tests::{fixture, mind};
use crate::ai_accounts::consent::{Consent, Sharing};

#[test]
fn choose_here_personal_settings_and_consent_are_resolved_at_the_pick() {
    let (mut catalogue, accounts) = fixture();
    catalogue.accounts.retain(|g| g.account == "openai");
    for gateway in [true, false] {
        for choice in [None, Some(Sharing::Off), Some(Sharing::Share)] {
            let consent = Consent { sharing: choice.map(|s| ("openai".to_owned(), s)).into_iter().collect(), ..Default::default() };
            let rows = model_rows(&mind("mind", gateway, true), &catalogue, &accounts, &consent, false, "", &[], "");
            assert!(!rows.iter().find(|r| r.id == "openai/o4-mini").unwrap().disabled);
            assert!(!rows.iter().any(|r| r.kind == "banner" || r.name.contains("Allow sharing")));
        }
    }
}

#[test]
fn choose_here_account_entry_remains_last_even_with_no_models() {
    let (mut catalogue, accounts) = fixture();
    for _ in 0..2 {
        let rows = model_rows(&mind("mind", true, true), &catalogue, &accounts, &Consent::default(), false, "", &[], "");
        assert_eq!(rows.last().unwrap().fix, "add-account");
        catalogue.accounts.clear();
    }
}

#[test]
fn choose_here_chat_does_not_offer_speech_guards_or_embeddings_even_as_recent() {
    let (mut catalogue, accounts) = fixture();
    for id in
        ["whisper-large-v3", "openai/gpt-oss-safeguard-20b", "prompt-guard-2", "canopylabs/orpheus-v1", "text-embedding-3", "llama-guard-3"]
    {
        let model = &mut catalogue.accounts[0].models[0];
        model.model = id.into();
        model.id = format!("openai/{id}");
        let key = model.id.clone();
        let rows = model_rows(&mind("mind", true, true), &catalogue, &accounts, &Consent::default(), false, "", std::slice::from_ref(&key), "");
        assert!(!rows.iter().any(|r| r.id == key), "{key}");
    }
}

#[test]
fn choose_here_old_mind_from_its_files_through_the_gateway() {
    check_old_mind(false);
}

#[test]
fn choose_here_new_save_through_the_same_gateway_without_settings() {
    check_old_mind(true);
}

fn check_old_mind(new: bool) {
    use super::{choices, decision::Pick, lock, CHOICES};
    use crate::ai_accounts::{self as aa, consent};
    use crate::provider_handoff as hand;
    use crate::wire::settings::{ProviderStore, ProviderStoreEntry};

    let h = crate::test_home::Home::new(if new { "new_mind_picker" } else { "old_mind_picker" });
    let own = h.path().join("mind.env");
    std::fs::write(&own, "YM_PRIMARY_BRAIN=nanogpt:original\n").unwrap();
    let entry = ProviderStoreEntry {
        id: "desk".into(),
        name: "Anthropic".into(),
        provider_type: "anthropic".into(),
        base_url: "https://api.anthropic.com/v1".into(),
        api_key: None,
        api_key_ref: None,
        unmigrated_key: None,
        auth_type: "none".into(),
        is_primary: true,
        is_fallback: false,
        model: "claude-sonnet".into(),
    };
    if new {
        let form = crate::wire::provider_panel::Form {
            name: entry.name,
            provider_type: entry.provider_type,
            base_url: entry.base_url,
            api_key: Some("sample".into()),
            auth_type: "x-api-key".into(),
            model: entry.model,
        };
        let providers = std::sync::Arc::new(std::sync::Mutex::new(ProviderStore::default()));
        let stored = crate::wire::provider_panel::save_and_share(
            &providers,
            "",
            form,
            Some(true),
            Some(std::sync::Arc::new(TestVault)),
            &mut |s| s.save(),
            &consent::path(),
        )
        .unwrap();
        assert!(stored.api_key_ref.is_some());
        assert!(!std::fs::read_to_string(crate::wire::settings::providers_path()).unwrap().contains("sample"));
    } else {
        ProviderStore { entries: vec![entry] }.save().unwrap();
    }
    let saved = ProviderStore::load();
    let accounts = aa::account::accounts(&saved.entries, &[], &Default::default(), &Default::default());
    let a = &accounts[0];
    let models = crate::wire::provider_models::parse_models(r#"{"data":[{"id":"claude-sonnet"}]}"#).unwrap();
    let group = aa::models::build(a, &[], Some(Ok(models)));
    let m = group.models.iter().find(|m| m.model == "claude-sonnet").unwrap().clone();
    aa::set_listing_for_test(accounts.clone(), aa::store::Catalogue { accounts: vec![group], at: 0 });
    let previous = std::mem::take(&mut *lock(&CHOICES));
    let mut old = choices::Choices::default();
    old.pick_model("mind", "previous/choice");
    choices::save(&choices::path(), &old).unwrap();
    *lock(&CHOICES) = old.clone();

    let mut who = mind("mind", false, true);
    who.name = "Yantrik Mind".into();
    // Only the fixture can read the Mind's own file. The shell gets its
    // announcement and resolves the label in exactly the usual way.
    let brain = std::fs::read_to_string(&own).unwrap();
    let detail = brain.trim().strip_prefix("YM_PRIMARY_BRAIN=").unwrap();
    let source = crate::runs_on::identity::from_reported(detail).0.label();
    assert_eq!(source, "NanoGPT");
    assert!(!hand::still_on_gateway("mind", Some(detail)));
    let choose = |who: &super::MindSeen| Pick::new(who, &source, a, &m, &consent::load(&consent::path()), false).unwrap();
    assert!(!hand::uses_gateway(h.path(), "mind"));
    if !new {
        for answer in [None, Some(Sharing::Off), Some(Sharing::Share)] {
            if let Some(value) = answer {
                consent::set(&consent::path(), &a.id, value).unwrap();
            }
            for gateway in [false, true] {
                who.on_gateway = gateway;
                let p = choose(&who);
                assert_eq!(p.switch, !gateway);
                assert_eq!(p.share, answer != Some(Sharing::Share));
                assert_eq!(p.words.contains("NanoGPT"), p.switch);
                assert_eq!(p.words.contains("goes to Anthropic"), p.share);
                assert_eq!(p.words.contains("Don't share"), answer == Some(Sharing::Off));
                assert_eq!(p.words.is_empty(), !p.switch && !p.share);
                // Dismissal does not write. An activation refusal restores both decisions.
                assert_eq!(choices::load(&choices::path()), old);
                assert_eq!(consent::load(&consent::path()).sharing.get(&a.id).copied(), answer);
                assert!(p.commit(|| Err("unavailable".into())).is_err());
                assert_eq!(choices::load(&choices::path()), old);
                assert_eq!(consent::load(&consent::path()).sharing.get(&a.id).copied(), answer);
            }
        }
        std::fs::remove_file(consent::path()).unwrap();
    }
    who.on_gateway = false;
    let pick = choose(&who);
    assert!(pick.switch);
    assert_eq!(pick.share, !new);
    let offer = hand::Offer {
        token: hand::Token(yantrik_gateway::tokens::mint().unwrap()),
        model: m.id.clone(),
        models: vec![m.clone()],
        rooms: Default::default(),
    };
    let plan = hand::adapter_for("mind").unwrap().plan_gateway(h.path(), &offer).unwrap();
    let body: serde_json::Value = serde_json::from_str(&plan.mind_post.unwrap().0).unwrap();
    assert_eq!(body["model"], yantrik_gateway::PICKED);
    let request = || crate::gateway::route_for("mind", body["model"].as_str().unwrap());
    // Exercise the HTTP handler with the token and model the Mind receives.
    // Only the remote chat service is a double. No socket or real key is used.
    let replies = std::sync::Arc::new(TestAccount::default());
    let tokens = yantrik_gateway::Tokens::in_memory();
    let key = body["api_key"].as_str().unwrap();
    tokens.register(key, yantrik_gateway::Grant { harness: "mind".into(), private_context: true }).unwrap();
    let gateway = yantrik_gateway::Gateway {
        tokens: std::sync::Arc::new(tokens),
        accounts: crate::gateway::accounts_without_keys(),
        upstream: replies.clone(),
        log: std::sync::Arc::new(yantrik_gateway::log::CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(),
        health: Default::default(),
        holds: Default::default(),
        ahead: Default::default(),
    };
    let chat = || {
        let req = yantrik_gateway::http::Request {
            method: "POST".into(),
            path: "/v1/chat/completions".into(),
            headers: vec![("authorization".into(), format!("Bearer {key}"))],
            body: serde_json::to_vec(&serde_json::json!({
                "model": body["model"], "messages": [{"role":"user", "content":"Hello"}]
            }))
            .unwrap(),
        };
        let mut response = Vec::new();
        gateway.respond(&req, &mut response);
        String::from_utf8(response).unwrap()
    };
    if !new {
        assert!(!chat().contains("Hello from the chosen model"));
    }
    assert_eq!(replies.0.load(std::sync::atomic::Ordering::SeqCst), 0);

    pick.commit(|| {
        let r = request().unwrap_or_else(|e| panic!("{}", e.message));
        assert_eq!(r.target.account, a.id);
        assert_eq!(r.target.model, "claude-sonnet");
        Ok(())
    })
    .unwrap();
    assert_eq!(consent::load(&consent::path()).sharing.get(&a.id), Some(&Sharing::Share));
    assert_eq!(choices::load(&choices::path()).of("mind").model, m.id);
    assert_eq!(choices::load(&choices::path()).of("hermes").model, "previous/choice", "Hermes follows the unchanged default");
    assert_eq!(super::choice_of("hermes").model, "previous/choice");
    let reply = chat();
    assert!(reply.contains("Hello from the chosen model"), "{reply}");
    assert_eq!(replies.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_to_string(own).unwrap(), "YM_PRIMARY_BRAIN=nanogpt:original\n");
    *lock(&CHOICES) = previous;
    aa::set_listing_for_test(Vec::new(), Default::default());
}

#[derive(Default)]
struct TestAccount(std::sync::atomic::AtomicUsize);

impl yantrik_gateway::upstream::Upstream for TestAccount {
    fn chat(&self, url: &str, _: Option<&str>, body: &[u8]) -> Result<yantrik_gateway::upstream::Reply, yantrik_gateway::upstream::Unreachable> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(url.contains("api.anthropic.com"));
        assert_eq!(serde_json::from_slice::<serde_json::Value>(body).unwrap()["model"], "claude-sonnet");
        let reply = br#"{"choices":[{"message":{"role":"assistant","content":"Hello from the chosen model"},"finish_reason":"stop"}]}"#;
        Ok(yantrik_gateway::upstream::Reply {
            status: 200,
            content_type: "application/json".into(),
            retry_after: None,
            observed: Default::default(),
            body: Box::new(std::io::Cursor::new(reply)),
        })
    }
}

struct TestVault;
impl crate::provider_vault::KeyVault for TestVault {
    fn store(&self, _: &str, _: &str) -> Result<(), crate::provider_vault::VaultError> {
        Ok(())
    }
    fn value(&self, _: &str) -> Result<Option<String>, crate::provider_vault::VaultError> {
        Ok(Some("sample".into()))
    }
    fn remove(&self, _: &str) -> Result<(), crate::provider_vault::VaultError> {
        Ok(())
    }
}

#[test]
fn choose_here_confirmations_require_a_pointer() {
    let kit = include_str!("../../../yantrik-ui-kit/slint/model_picker.slint");
    let form = include_str!("../../../yantrik-ui-slint/ui/add_provider_panel.slint");
    for (source, label) in [(kit, "Use it"), (form, "Save and let my minds use it")] {
        let button = source.split_once(&format!("label: \"{label}\";")[..]).unwrap().1.split_once("clicked =>").unwrap().0;
        assert!(button.contains("pointer-only: true;"), "{label}");
    }
    assert!(kit.contains("accessible-action-default => { if (root.enabled && !root.pointer-only)"));
}

#[test]
fn choose_here_a_lane_without_a_private_model_is_held() {
    let (catalogue, accounts) = fixture();
    let c = Consent { sharing: [("openai".to_owned(), Sharing::Lane)].into_iter().collect(), ..Default::default() };
    let who = mind("mind", true, true);
    let rows = model_rows(&who, &catalogue, &accounts, &c, false, "", &[], "");
    let row = rows.iter().find(|r| r.id == "openai/o4-mini").unwrap();
    assert!(row.disabled && row.reason.contains("private model"));
}

#[test]
fn choose_here_a_valid_lane_names_what_will_answer() {
    let _home = crate::test_home::Home::new("picker_lane");
    let (catalogue, accounts) = fixture();
    crate::ai_accounts::set_listing_for_test(accounts.clone(), catalogue.clone());
    let c = Consent {
        sharing: [("openai".to_owned(), Sharing::Lane)].into_iter().collect(),
        lane: Some("home/qwen3:8b".into()),
        ..Default::default()
    };
    let who = mind("mind", true, true);
    let p = super::decision::Pick::new(&who, "", &accounts[0], catalogue.find("openai/o4-mini").unwrap(), &c, false).unwrap();
    crate::ai_accounts::set_listing_for_test(vec![], Default::default());
    assert!(!p.share && !p.switch);
    assert!(p.words.contains("private model") && p.words.contains("qwen3:8b"), "{}", p.words);
}

#[test]
fn choose_here_sharing_names_the_other_minds_but_a_pick_does_not_change_them() {
    let _home = crate::test_home::Home::new("picker_others");
    let (catalogue, accounts) = fixture();
    let who = mind("mind", true, true);
    let old = super::lock(&super::SEEN).take();
    for on_gateway in [false, true] {
        *super::lock(&super::SEEN) = Some((std::time::Instant::now(), vec![who.clone(), mind("hermes", on_gateway, true)]));
        let p =
            super::decision::Pick::new(&who, "", &accounts[0], catalogue.find("openai/o4-mini").unwrap(), &Consent::default(), false).unwrap();
        assert_eq!(p.words.contains("Your other minds may then use OpenAI too."), on_gateway);
    }
    *super::lock(&super::SEEN) = old;
}
