//! Regression cases from the second review of #1938. All files live in a test home.
use super::{forwarded, list_one, models, set_listing_for_test, store};
use crate::gateway::forwards;
use crate::wire::settings::{ProviderStore, ProviderStoreEntry};
use std::io::{Read, Write};
use std::net::TcpListener;
use yantrik_gateway::Sharing;

fn provider(url: &str) -> ProviderStoreEntry {
    ProviderStoreEntry {
        id: "desk".into(),
        name: "desk".into(),
        model: "alias".into(),
        base_url: url.into(),
        provider_type: "ollama".into(),
        is_primary: true,
        is_fallback: false,
        api_key: None,
        api_key_ref: None,
        unmigrated_key: None,
        auth_type: "none".into(),
    }
}

#[test]
fn a_timeout_must_not_reclassify_a_cloud_alias() {
    let _h = crate::test_home::Home::new("alias_timeout");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let entries = vec![provider(&format!("http://{}/v1", server.local_addr().unwrap()))];
    let a = forwards::saved(&entries[0], &entries).unwrap();
    let first = std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        let mut buf = [0; 2048];
        let len = socket.read(&mut buf).unwrap();
        let body = r#"{"models":[{"name":"alias","remote_host":"cloud"}]}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        drop(socket);
        (server, String::from_utf8_lossy(&buf[..len]).into_owned())
    });
    let (initial, _) = list_one(&a, &entries, &|_| None);
    let (_silent, request) = first.join().unwrap();
    assert!(initial.models[0].remote == Some(true));
    let cached = store::Catalogue { accounts: vec![initial], at: 1 };
    store::save(&store::path(), &cached).unwrap();
    set_listing_for_test(vec![a.clone()], cached);
    let (later, _) = list_one(&a, &entries, &|_| None);
    set_listing_for_test(Vec::new(), Default::default());
    assert!(matches!(later.listing, models::Listing::Failed(_)));
    assert!(later.models[0].remote == Some(true), "a timeout forgot where the model ran");
    assert!(request.starts_with("GET /api/tags "), "{request}");
    // A compatibility list has no origin. Only the native list can clear a cloud alias.
    let listed = |body| models::build(&a, &[], Some(crate::wire::provider_models::parse_models(body)));
    let mut compat = listed(r#"{"data":[{"id":"alias"}]}"#);
    compat.carry_origins(&later);
    assert!(compat.models[0].remote == Some(true));
    let mut local = listed(r#"{"models":[{"name":"alias"}]}"#);
    local.carry_origins(&compat);
    assert!(local.models[0].remote == Some(false));
}

#[test]
fn old_cache_does_not_vouch_for_a_models_origin() {
    let _h = crate::test_home::Home::new("old_origin");
    let entry = provider("http://localhost:11434");
    let a = forwards::saved(&entry, std::slice::from_ref(&entry)).unwrap();
    let mut old = serde_json::to_value(&models::build(&a, &[], None).models[0]).unwrap();
    old.as_object_mut().unwrap().remove("remote");
    let model: models::CatalogueModel = serde_json::from_value(old).unwrap();
    assert_eq!(model.remote, None);
    assert!(forwards::listed(&a, &model, &Default::default()).unasked);
}

#[test]
fn a_tool_must_not_post_to_an_unanswered_model() {
    use yantrik_companion::tools::{build_registry, PermissionLevel, ToolContext};
    let _h = crate::test_home::Home::new("diagram_forwarding");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut config = yantrik_companion::config::CompanionConfig::default();
    config.llm.backend = "ollama".into();
    config.llm.tool_model_check = Some(crate::direct::check_tool);
    config.llm.api_model = Some("diagram:cloud".into());
    config.llm.api_base_url = Some(format!("http://{}/v1", server.local_addr().unwrap()));
    let tools = build_registry(&config);
    let db = yantrikdb_core::YantrikDB::new(":memory:", 384).unwrap();
    let ctx = ToolContext {
        db: &db,
        max_permission: PermissionLevel::Dangerous,
        registry_metadata: None,
        task_manager: None,
        incognito: true,
        agent_spawner: None,
    };
    server.set_nonblocking(true).unwrap();
    let served = std::thread::spawn(move || {
        for _ in 0..100 {
            if let Ok((mut stream, _)) = server.accept() {
                let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    });
    let simple = tools.execute(
        &ctx,
        "extract_search_results",
        &serde_json::json!({
            "page_text":"Cedar Street Books\nIndependent bookstore open daily", "extract_fields":"name"
        }),
    );
    assert!(simple.contains("Cedar Street Books"), "{simple}");
    let reply = tools.execute(&ctx, "generate_diagram", &serde_json::json!({"description":"test only"}));
    assert!(!served.join().unwrap() && reply.contains("asks you first"), "{reply}");
    let path = forwarded::path();
    let url = config.llm.api_base_url.as_deref().unwrap();
    forwarded::set_answer(&path, "@companion-config", url, Sharing::Share).unwrap();
    assert!(crate::direct::check_tool("ollama", url, "diagram:cloud").is_ok());
    forwarded::set_answer(&path, "@companion-config", url, Sharing::Off).unwrap();
    let denied = tools.execute(&ctx, "generate_diagram", &serde_json::json!({"description":"test only"}));
    assert!(denied.contains("Sharing with this model is off"), "{denied}");
}

#[test]
fn old_assignment_is_moved_after_marking_its_provider() {
    use crate::provider_handoff as hand;
    let h = crate::test_home::Home::new("old_forwarded_provider");
    let mut p = provider("http://127.0.0.1:8765/v1");
    p.provider_type = "custom".into();
    ProviderStore { entries: vec![p.clone()] }.save().unwrap();
    let old = hand::adapter_for("deepseek").unwrap().plan(h.path(), &p).unwrap();
    hand::apply(h.path(), &old).unwrap();
    let file = h.path().join(".config/yantrik/deepseek.json");
    let read = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(read()["base_url"], p.base_url);
    forwarded::set_passes_on(&forwarded::path(), "desk", true).unwrap();
    crate::wire::harness_provider::pick_changed();
    assert_eq!(read()["base_url"], yantrik_gateway::base_url());
    let once = read();
    crate::wire::harness_provider::pick_changed();
    assert_eq!(read(), once);
}

#[test]
fn unreadable_answers_block_all_home_servers_and_survive_writes() {
    let _h = crate::test_home::Home::new("unreadable_answer");
    let path = forwarded::path();
    forwarded::set_passes_on(&path, "desk", true).unwrap();
    std::fs::write(&path, "{broken").unwrap();
    let p = provider("http://localhost:11434");
    let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    assert!(forwards::judge(&a, "local", &forwarded::load(&path)).unasked);
    assert!(crate::wire::ai_accounts_card::for_describe().to_string().contains("cannot read ai-forwarded.json"));
    assert!(forwarded::set_answer(&path, "desk", &p.base_url, Sharing::Share).is_err());
    assert!(forwarded::set_passes_on(&path, "desk", false).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
}

#[test]
fn broadening_the_switch_is_not_a_broader_share() {
    let _h = crate::test_home::Home::new("broader_scope");
    let path = forwarded::path();
    forwarded::set_answer(&path, "desk", "url", Sharing::Share).unwrap();
    forwarded::set_passes_on(&path, "desk", true).unwrap();
    assert!(forwarded::load(&path).answer("desk", "url").is_none());
}

#[test]
fn config_only_can_change_its_answer() {
    let _h = crate::test_home::Home::new("config_only");
    let (url, model) = crate::wire::ai_status::config_target();
    crate::wire::ai_status::set_config_target("http://127.0.0.1:11434/v1", "alias:cloud");
    let details = crate::wire::ai_accounts_card::for_describe().to_string();
    crate::wire::ai_status::set_config_target(&url, &model);
    assert!(details.contains("@companion-config"), "{details}");
}

#[test]
fn origin_review_first_start_and_config_only() {
    let _h = crate::test_home::Home::new("no_origin");
    set_listing_for_test(vec![], Default::default());
    assert!(!crate::direct::allowed("ollama", "http://127.0.0.1:9900/v1", "alias"));
    assert!(!crate::direct::allowed("api", "http://127.0.0.1:11434/v1", "alias"));
    assert!(crate::direct::allowed("vllm", "http://127.0.0.1:8000/v1", "alias"));
    assert!(crate::direct::allowed("custom", "http://127.0.0.1:1234/v1", "alias"));
}

#[test]
fn origin_review_older_compatible_servers_keep_their_private_models() {
    let _h = crate::test_home::Home::new("vllm_cache");
    for kind in ["vllm", "custom", "llamacpp"] {
        let mut p = provider("http://localhost:1234/v1");
        p.provider_type = kind.into();
        let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
        let mut old = serde_json::to_value(models::build(&a, &[], None)).unwrap();
        old.as_object_mut().unwrap().remove("endpoint");
        old.as_object_mut().unwrap().remove("ollama");
        old["models"][0].as_object_mut().unwrap().remove("remote");
        let cached = serde_json::from_value(old).unwrap();
        set_listing_for_test(vec![a.clone()], store::Catalogue { accounts: vec![cached], at: 1 });
        assert!(forwards::at_home(&a, "alias"), "{kind} before listing");
        let mut listed = models::build(&a, &[], Some(crate::wire::provider_models::parse_models(r#"{"data":[{"id":"alias"}]}"#)));
        listed.carry_origins(&super::catalogue().accounts[0]);
        set_listing_for_test(vec![a.clone()], store::Catalogue { accounts: vec![listed], at: 2 });
        assert!(forwards::at_home(&a, "alias"), "{kind} after listing");
        let id = models::gateway_id(&a.id, "alias");
        super::consent::set_lane(&super::consent::path(), Some(&id)).unwrap();
        assert_eq!(crate::direct::lane(), Some(id));
        assert!(!forwards::at_home(&a, "alias-cloud"));
    }
    set_listing_for_test(vec![], Default::default());
}

#[test]
fn origin_review_ollama_down_compatible_only_then_native() {
    let _h = crate::test_home::Home::new("offline_then_up");
    let p = provider("http://127.0.0.1:9/v1");
    let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    set_listing_for_test(vec![], Default::default());
    let (offline, _) = list_one(&a, std::slice::from_ref(&p), &|_| None);
    assert!(matches!(offline.listing, models::Listing::Failed(_)));
    assert!(forwards::listed(&a, &offline.models[0], &Default::default()).unasked);
    for (body, here) in [(r#"{"data":[{"id":"alias"}]}"#, false), (r#"{"models":[{"name":"alias"}]}"#, true)] {
        let group = models::build(&a, &[], Some(crate::wire::provider_models::parse_models(body)));
        set_listing_for_test(vec![a.clone()], store::Catalogue { accounts: vec![group], at: 3 });
        assert_eq!(forwards::at_home(&a, "alias"), here);
        assert!(!forwards::at_home(&a, "not-on-the-list"));
    }
    set_listing_for_test(vec![], Default::default());
}

#[test]
fn origin_review_saved_local_assignment_waits_for_evidence_without_moving() {
    use crate::provider_handoff as hand;
    let h = crate::test_home::Home::new("deepseek_known_later");
    let p = provider("http://127.0.0.1:9201/v1");
    ProviderStore { entries: vec![p.clone()] }.save().unwrap();
    let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    let old = hand::adapter_for("deepseek").unwrap().plan(h.path(), &p).unwrap();
    hand::apply(h.path(), &old).unwrap();
    let file = h.path().join(".config/yantrik/deepseek.json");
    let bytes = std::fs::read(&file).unwrap();
    let mut old = serde_json::to_value(models::build(&a, &[], None)).unwrap();
    old.as_object_mut().unwrap().remove("endpoint");
    old.as_object_mut().unwrap().remove("ollama");
    old["models"][0].as_object_mut().unwrap().remove("remote");
    let cached = serde_json::from_value(old).unwrap();
    set_listing_for_test(vec![a.clone()], store::Catalogue { accounts: vec![cached], at: 1 });
    crate::wire::harness_provider::protect_assignments();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert!(crate::forward_question::pending("deepseek"));
    let destination = crate::wire::harness_provider::assigned_destination("deepseek").unwrap();
    assert!(destination.line.contains("cannot verify"));
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    let native = models::build(&a, &[], Some(crate::wire::provider_models::parse_models(r#"{"models":[{"name":"alias"}]}"#)));
    set_listing_for_test(vec![a], store::Catalogue { accounts: vec![native], at: 2 });
    crate::wire::harness_provider::protect_assignments();
    assert!(!crate::forward_question::pending("deepseek"));
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    set_listing_for_test(vec![], Default::default());
}

#[test]
fn origin_review_start_again_keeps_bytes_and_never_resets_a_readable_file() {
    let _h = crate::test_home::Home::new("start_again");
    let path = forwarded::path();
    forwarded::set_passes_on(&path, "desk", true).unwrap();
    assert!(forwarded::start_again(&path, vec![]).is_err());
    let broken = [0xff, b'{'];
    std::fs::write(&path, broken).unwrap();
    let backup = forwarded::start_again(&path, vec!["desk".into()]).unwrap();
    assert_eq!(std::fs::read(path.with_file_name(backup)).unwrap(), broken);
    let fresh = forwarded::load(&path);
    assert!(!fresh.unreadable && fresh.answers.is_empty());
    let mut p = provider("http://localhost:1234/v1");
    p.provider_type = "custom".into();
    let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    let held = forwards::judge(&a, "alias", &fresh);
    assert!(held.unknown && held.unasked);
    assert!(forwarded::start_again(&path, vec![]).is_err());
    forwarded::set_passes_on(&path, "desk", false).unwrap();
    assert!(forwards::at_home(&a, "alias"));
}

#[test]
fn origin_review_native_answer_on_a_custom_port_survives_compatible_lists() {
    let _h = crate::test_home::Home::new("native_once");
    let mut p = provider("http://localhost:9900/v1");
    p.provider_type = "custom".into();
    let mut a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    let build = |text| models::build(&a, &[], Some(crate::wire::provider_models::parse_models(text)));
    let first = build(r#"{"models":[{"name":"alias"},{"name":"other","remote_model":"big"}]}"#);
    let mut next = build(r#"{"data":[{"id":"alias"},{"id":"new"}]}"#);
    next.carry_origins(&first);
    let cache = store::Catalogue { accounts: vec![next], at: 1 };
    store::save(&store::path(), &cache).unwrap();
    set_listing_for_test(vec![a.clone()], store::load(&store::path()));
    assert!(forwards::at_home(&a, "alias"));
    assert!(forwards::judge(&a, "new", &Default::default()).unknown);
    let away = forwards::judge(&a, "other", &Default::default());
    assert!(away.unasked && !away.unknown);
    forwarded::set_passes_on(&forwarded::path(), &a.id, true).unwrap();
    assert!(!forwards::at_home(&a, "alias"));
    forwarded::set_passes_on(&forwarded::path(), &a.id, false).unwrap();
    a.provider_type = "ollama".into();
    a.base_url = "http://localhost:9901/v1".into();
    assert!(!forwards::at_home(&a, "alias"));
    assert!(forwards::listed(&a, &first.models[0], &Default::default()).unknown);
    set_listing_for_test(vec![], Default::default());
}

#[test]
fn fourth_review_latest_tag_is_the_same_model_after_a_timeout() {
    let _home = crate::test_home::Home::new("ollama_latest");
    let p = provider("http://localhost:11434");
    let a = forwards::saved(&p, std::slice::from_ref(&p)).unwrap();
    let first = models::build(&a, &[], Some(crate::wire::provider_models::parse_models(
        r#"{"models":[{"name":"alias:latest"},{"name":"plain"},{"name":"away:latest","remote_host":"cloud"}]}"#,
    )));
    let mut later = models::build(&a, &[], None);
    later.carry_origins(&first);
    for group in [first, later] {
        set_listing_for_test(vec![a.clone()], store::Catalogue { accounts: vec![group], at: 1 });
        for name in ["alias", "alias:latest", "plain:latest", "plain"] {
            assert!(forwards::at_home(&a, name), "{name}");
        }
        assert!(forwards::judge(&a, "plain:v2", &Default::default()).unknown);
        let away = forwards::judge(&a, "away", &Default::default());
        assert!(away.unasked && !away.unknown);
    }
    set_listing_for_test(vec![], Default::default());
}

#[test]
fn fourth_review_refusal_removes_an_unknown_direct_destination_for_every_caller() {
    use crate::provider_handoff as hand;
    for answer in [Sharing::Off, Sharing::Lane] {
        let h = crate::test_home::Home::new(&format!("denied_assignment_{}", answer.as_str()));
        let p = provider("http://127.0.0.1:9301/v1");
        ProviderStore { entries: vec![p.clone()] }.save().unwrap();
        let old = hand::adapter_for("deepseek").unwrap().plan(h.path(), &p).unwrap();
        hand::apply(h.path(), &old).unwrap();
        set_listing_for_test(vec![], Default::default());
        let to = crate::wire::harness_provider::assigned_destination("deepseek").unwrap();
        to.remember(answer).unwrap();
        let bytes = std::fs::read(h.path().join(".config/yantrik/deepseek.json")).unwrap();
        assert_eq!(serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["base_url"], yantrik_gateway::base_url());
        assert!(hand::uses_gateway(h.path(), "deepseek"));
    }
}
