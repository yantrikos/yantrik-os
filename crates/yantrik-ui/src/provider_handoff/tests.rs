use super::*;

/// A scratch home for a test that applies a plan. Applying registers and withdraws tokens in the
/// gateway's one in-memory set (`gateway::tokens()`), which a test elsewhere (the start-free card's) reads
/// back, so it takes the crate-wide test lock (`test_home`) for as long as it lives, as every test that
/// touches the shell's process-wide state does: two of them at once is a race.
pub(super) struct Home(pub(super) PathBuf, #[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Home {
    pub(super) fn new(name: &str) -> Home {
        let turn = crate::test_home::hold_home();
        let dir = std::env::temp_dir().join(format!("handoff-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".config/yantrik")).unwrap();
        Home(dir, turn)
    }
    fn deepseek(&self) -> PathBuf {
        self.0.join(".config/yantrik/deepseek.json")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const KEY: &str = "nvapi-SECRET-4f3e2d1c";

fn nim() -> ProviderStoreEntry {
    ProviderStoreEntry {
        id: "p-nim".into(),
        name: "NVIDIA NIM".into(),
        provider_type: "nvidia-nim".into(),
        base_url: "https://integrate.api.nvidia.com/v1".into(),
        api_key: Some(KEY.into()),
        api_key_ref: None,
        unmigrated_key: None,
        auth_type: "bearer".into(),
        is_primary: true,
        is_fallback: false,
        model: "nvidia/nemotron-3-super-120b-a12b".into(),
    }
}

pub(super) fn json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn deepseek_is_given_the_address_model_and_key_and_keeps_the_rest_of_its_file() {
    let home = Home::new("merge");
    std::fs::write(home.deepseek(), r#"{"base_url":"https://api.deepseek.com/v1","api_key_env":"DEEPSEEK_API_KEY","max_steps":12,"decider":{"kind":"jev"}}"#).unwrap();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();

    let written = json(&home.deepseek());
    assert_eq!(written["base_url"], "https://integrate.api.nvidia.com/v1");
    assert_eq!(written["model"], "nvidia/nemotron-3-super-120b-a12b");
    assert_eq!(written["api_key"], KEY, "the key is in the file the harness reads");
    assert!(written.get("api_key_env").is_none(), "a variable naming a key it no longer uses is dropped");
    assert_eq!(written["max_steps"], 12, "the person's other settings stay");
    assert_eq!(written["decider"]["kind"], "jev");
}

#[test]
fn the_key_is_in_the_600_file_and_nowhere_the_person_or_a_log_can_read_it() {
    let home = Home::new("secret");
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    let card = plan.card(&home.0);
    assert!(!card.contains(KEY) && card.contains("~/.config/yantrik/deepseek.json"), "{card}");
    assert!(!format!("{plan:?}").contains(KEY), "not even in Debug");
    let m = apply(&home.0, &plan).unwrap();
    let marker_text = std::fs::read_to_string(marker_path(&home.0, "deepseek")).unwrap();
    assert!(!marker_text.contains(KEY), "{marker_text}");
    assert_eq!(m.provider_name, "NVIDIA NIM");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [home.deepseek(), marker_path(&home.0, "deepseek")] {
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{} is {mode:o}", p.display());
        }
    }
}

#[test]
fn revert_puts_back_the_persons_own_file_even_after_two_assignments() {
    let home = Home::new("revert");
    let original = r#"{"base_url":"https://api.deepseek.com/v1","api_key_env":"DEEPSEEK_API_KEY"}"#;
    std::fs::write(home.deepseek(), original).unwrap();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    // A second assignment must not keep the first assignment as "the original".
    let mut other = nim();
    other.name = "OpenRouter".into();
    other.provider_type = "openrouter".into();
    other.base_url = "https://openrouter.ai/api/v1".into();
    other.model = "x/y".into();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &other).unwrap();
    apply(&home.0, &plan).unwrap();
    assert!(row_line(&home.0, "deepseek").contains("OpenRouter · x/y"));

    revert(&home.0, "deepseek").unwrap();
    assert_eq!(std::fs::read_to_string(home.deepseek()).unwrap(), original);
    assert!(marker(&home.0, "deepseek").is_none());
    assert_eq!(row_line(&home.0, "deepseek"), "Provider: its own settings");
}

#[test]
fn a_harness_with_no_file_of_its_own_has_the_written_one_removed_on_revert() {
    let home = Home::new("fresh");
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    assert!(home.deepseek().exists());
    revert(&home.0, "deepseek").unwrap();
    assert!(!home.deepseek().exists(), "there was nothing before, so there is nothing after");
}

#[test]
fn a_provider_with_no_model_chosen_is_refused_with_what_to_do() {
    let home = Home::new("nomodel");
    let mut p = nim();
    p.model.clear();
    let err = adapter_for("deepseek").unwrap().plan(&home.0, &p).unwrap_err();
    assert!(err.contains("pick one"), "{err}");
    assert!(!home.deepseek().exists(), "nothing written");
}

#[test]
fn a_file_that_is_not_json_is_left_alone() {
    let home = Home::new("garbage");
    std::fs::write(home.deepseek(), "not json at all").unwrap();
    assert!(adapter_for("deepseek").unwrap().plan(&home.0, &nim()).is_err());
    assert_eq!(std::fs::read_to_string(home.deepseek()).unwrap(), "not json at all");
}

#[test]
fn only_harnesses_with_an_adapter_offer_it() {
    assert!(adapter_for("deepseek").is_some());
    for id in ["pi", "hermes", "openclaw", "companion", "mind"] {
        assert!(adapter_for(id).is_some(), "{id} can be given Yantrik models");
    }
    assert!(adapter_for("echo").is_none(), "a harness nobody wrote an adapter for keeps its own settings");
    let home = Home::new("line");
    assert_eq!(row_line(&home.0, "echo"), "");
    assert_eq!(row_line(&home.0, "hermes"), "Provider: its own settings");
}

#[test]
fn a_known_provider_at_another_address_is_allowed_and_the_card_says_whose_it_is_not() {
    let home = Home::new("override");
    let mut own_box = nim();
    own_box.base_url = "http://my-nim.lan:8000/v1".into();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &own_box).unwrap();
    assert_eq!(plan.destination, "http://my-nim.lan:8000/v1");
    let card = plan.card(&home.0);
    assert!(card.contains("my-nim.lan:8000 (not NVIDIA NIM's own address, integrate.api.nvidia.com)"), "{card}");
    assert!(plan.sentence(&home.0).contains("not NVIDIA NIM's own address"));

    // Its own address, and local runtimes and Custom, say nothing of the kind.
    let own = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    assert!(own.own_address.is_none() && !own.card(&home.0).contains("not NVIDIA"));
    let mut ollama = nim();
    ollama.provider_type = "ollama".into();
    ollama.base_url = "http://192.168.4.35:11434/v1".into();
    ollama.api_key = None;
    assert_eq!(address(&ollama), ("http://192.168.4.35:11434/v1".to_string(), None));
    let mut custom = nim();
    custom.provider_type = "custom".into();
    custom.base_url = "https://my-gateway.example/v1".into();
    assert_eq!(address(&custom).1, None);
}

#[test]
fn the_approval_sentence_says_where_the_key_goes_and_never_the_key() {
    let home = Home::new("sentence");
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    let s = plan.sentence(&home.0);
    assert!(s.contains("integrate.api.nvidia.com") && s.contains("~/.config/yantrik/deepseek.json"), "{s}");
    assert!(!s.contains(KEY));
    let mut plain = nim();
    plain.provider_type = "custom".into();
    plain.base_url = "http://gateway.example.com/v1".into();
    let card = adapter_for("deepseek").unwrap().plan(&home.0, &plain).unwrap().card(&home.0);
    assert!(card.contains("plain http"), "{card}");
}

/// Review of #856, finding 1: the hand-off card and its approval sentence name the address the
/// key goes to by its drawable host (`shown_host`), never the raw `host`, which for
/// `https://user:p/w@aig.example/v1` is "user:p". The plain-http warning is still decided on the
/// address as it is.
#[test]
fn the_card_and_the_approval_sentence_never_draw_a_part_of_the_sign_in_details() {
    let home = Home::new("signin");
    for url in crate::runs_on::tests::HOSTILE_URLS {
        for provider_type in ["custom", "nvidia-nim"] {
            let mut entry = nim();
            entry.provider_type = provider_type.into();
            entry.base_url = url.to_string();
            let plan = adapter_for("deepseek").unwrap().plan(&home.0, &entry).unwrap();
            let (card, sentence) = (plan.card(&home.0), plan.sentence(&home.0));
            for shown in [&card, &sentence] {
                crate::runs_on::tests::assert_clean(url, shown);
                assert!(!shown.contains(KEY), "{shown}");
            }
        }
    }
    let mut odd = nim();
    odd.provider_type = "custom".into();
    odd.base_url = "https://user:p/w@aig.example/v1".into();
    let s = adapter_for("deepseek").unwrap().plan(&home.0, &odd).unwrap().sentence(&home.0);
    assert!(s.contains("at an address not shown, as it may hold sign-in details with"), "{s}");
    odd.base_url = "https://user:pw@aig.example/v1?api-key=x#f".into();
    let card = adapter_for("deepseek").unwrap().plan(&home.0, &odd).unwrap().card(&home.0);
    assert!(card.contains(" at aig.example with "), "{card}");
    odd.base_url = "http://user:pw@gateway.example.com/v1".into();
    let card = adapter_for("deepseek").unwrap().plan(&home.0, &odd).unwrap().card(&home.0);
    assert!(card.contains("plain http") && card.contains(" at gateway.example.com with "), "{card}");
    odd.base_url = "http://u@127.0.0.1:11434/v1".into();
    let card = adapter_for("deepseek").unwrap().plan(&home.0, &odd).unwrap().card(&home.0);
    assert!(!card.contains("plain http"), "a local address is decided as local: {card}");
}

#[test]
fn revert_refuses_a_record_naming_files_it_never_writes_and_moves_nothing() {
    let home = Home::new("tamper");
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    let victim = home.0.join("important.txt");
    std::fs::write(&victim, "keep me").unwrap();
    let mut m = marker(&home.0, "deepseek").unwrap();
    m.files.push(Touched { path: victim.clone(), backup: None, ..Default::default() });
    std::fs::write(marker_path(&home.0, "deepseek"), serde_json::to_string(&m).unwrap()).unwrap();
    let err = revert(&home.0, "deepseek").unwrap_err();
    assert!(err.contains("never writes"), "{err}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
    assert!(home.deepseek().exists(), "nothing was undone");
}

#[test]
fn the_persons_copy_survives_an_apply_that_failed_after_writing() {
    let home = Home::new("partial");
    let original = r#"{"api_key_env":"DEEPSEEK_API_KEY"}"#;
    std::fs::write(home.deepseek(), original).unwrap();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    // As if the marker had never been written: the config holds the key, the copy the original.
    std::fs::remove_file(marker_path(&home.0, "deepseek")).unwrap();
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    assert_eq!(std::fs::read_to_string(backup_path(&home.deepseek())).unwrap(), original, "the copy was not replaced by the assigned file");
    revert(&home.0, "deepseek").unwrap();
    assert_eq!(std::fs::read_to_string(home.deepseek()).unwrap(), original);
}

#[test]
fn local_is_decided_by_the_address_not_its_first_characters() {
    assert!(is_local("http://127.0.0.1:11434/v1"));
    assert!(is_local("http://172.20.1.5:8000/v1"), "172.16/12 is private");
    assert!(is_local("http://[::1]:11434"));
    assert!(is_local("http://ollama-box.local:11434"));
    assert!(!is_local("http://10.example.com/v1"), "a hostname beginning with 10. is not an address");
    assert!(!is_local("http://127.attacker.net/v1"));
    assert!(!is_local("http://8.8.8.8/v1"));
}

// ── Use Yantrik models ──────────────────────────────────────────────

fn offer() -> Offer {
    let caps = yantrik_ml::model_caps::caps_for("groq", "openai/gpt-oss-120b", Some(131_072), Some(true));
    Offer {
        token: Token(yantrik_gateway::tokens::mint().unwrap()),
        model: "free-groq/openai/gpt-oss-120b".into(),
        models: vec![crate::ai_accounts::models::CatalogueModel {
            id: "free-groq/openai/gpt-oss-120b".into(),
            account: "free-groq".into(),
            model: "openai/gpt-oss-120b".into(),
            name: "openai/gpt-oss-120b".into(),
            caps,
        }], rooms: super::pi_room_tests::rooms(),
    }
}

/// The gateway's tokens are one set for the whole test run, one per harness: the tests that give
/// DeepSeek a token take turns.
static DEEPSEEK_TOKEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_harness_given_yantrik_models_holds_a_gateway_token_never_a_key() {
    let _turn = DEEPSEEK_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new("gw-deepseek");
    std::fs::write(home.deepseek(), r#"{"base_url":"https://api.deepseek.com/v1","api_key":"sk-old-SECRET","max_steps":12}"#).unwrap();
    let o = offer();
    let plan = adapter_for("deepseek").unwrap().plan_gateway(&home.0, &o).unwrap();
    let card = plan.card(&home.0);
    assert!(card.contains("token") && card.contains("never a key") && !card.contains(&o.token.0), "{card}");
    assert!(card.contains("free-groq/openai/gpt-oss-120b now"), "what `picked` is now: {card}");
    assert!(!format!("{plan:?}").contains(&o.token.0), "not even in Debug");
    apply(&home.0, &plan).unwrap();
    let written = json(&home.deepseek());
    assert_eq!(written["base_url"], "http://127.0.0.1:7460/v1");
    assert_eq!(written["model"], "picked", "whatever is picked in the ask bar, at each call");
    assert_eq!(written["api_key"], o.token.0.as_str());
    assert_eq!(written["max_steps"], 12, "the rest of its file stays");
    assert_eq!(crate::gateway::tokens().verify(&o.token.0).unwrap().harness, "deepseek", "the gateway takes it from now on");
    assert!(uses_gateway(&home.0, "deepseek"));
    assert!(row_line(&home.0, "deepseek").contains("Yantrik models"));

    revert(&home.0, "deepseek").unwrap();
    assert!(crate::gateway::tokens().verify(&o.token.0).is_none(), "Revert withdraws the token");
    assert_eq!(json(&home.deepseek())["api_key"], "sk-old-SECRET", "and puts the person's own file back");
    assert!(!uses_gateway(&home.0, "deepseek"));
}

#[test]
fn pi_gets_one_provider_of_its_own_beside_the_ones_the_person_keeps() {
    let home = Home::new("gw-pi");
    std::fs::create_dir_all(home.0.join(".pi/agent")).unwrap();
    std::fs::write(home.0.join(".pi/agent/models.json"), r#"{"providers":{"ollama":{"baseUrl":"http://localhost:11434/v1","api":"openai-completions","models":[]}}}"#).unwrap();
    let o = offer();
    let plan = adapter_for("pi").unwrap().plan_gateway(&home.0, &o).unwrap();
    assert!(plan.private_context, "every mind has YantrikDB memory, so every token carries private context");
    apply(&home.0, &plan).unwrap();
    let models = json(&home.0.join(".pi/agent/models.json"));
    assert!(models["providers"]["ollama"].is_object(), "the person's own provider stays");
    let ours = &models["providers"]["yantrik"];
    assert_eq!(ours["baseUrl"], "http://127.0.0.1:7460/v1");
    assert_eq!(ours["apiKey"], o.token.0.as_str());
    assert_eq!(ours["models"][0]["id"], "picked");
    assert_eq!(ours["models"][1]["id"], "free-groq/openai/gpt-oss-120b");
    assert_eq!(ours["models"][1]["reasoning"], true);
    let pi = json(&home.0.join(".config/yantrik/pi.json"));
    assert_eq!((pi["provider"].as_str(), pi["model"].as_str()), (Some("yantrik"), Some("picked")));
    revert(&home.0, "pi").unwrap();
    assert!(json(&home.0.join(".pi/agent/models.json"))["providers"].get("yantrik").is_none());
    assert!(!home.0.join(".config/yantrik/pi.json").exists(), "a file that was not there is removed");
}

#[test]
fn hermes_and_openclaw_are_written_their_own_way_and_json5_is_left_alone() {
    let home = Home::new("gw-hermes");
    std::fs::create_dir_all(home.0.join(".hermes")).unwrap();
    std::fs::write(home.0.join(".hermes/config.yaml"), "model: anthropic/claude-opus\nmemory:\n  provider: yantrikdb\n").unwrap();
    let o = offer();
    let plan = adapter_for("hermes").unwrap().plan_gateway(&home.0, &o).unwrap();
    assert!(plan.private_context, "Hermes keeps a memory of the person");
    assert!(plan.card(&home.0).contains("comments are not kept"));
    let yaml: serde_yaml::Value = serde_yaml::from_str(&plan.writes[0].content).unwrap();
    assert_eq!(yaml["model"]["default"].as_str(), Some("picked"));
    assert_eq!(yaml["model"]["provider"].as_str(), Some("custom"));
    assert_eq!(yaml["model"]["base_url"].as_str(), Some("http://127.0.0.1:7460/v1"));
    assert_eq!(yaml["memory"]["provider"].as_str(), Some("yantrikdb"), "the rest of its settings stay");

    std::fs::create_dir_all(home.0.join(".openclaw")).unwrap();
    std::fs::write(home.0.join(".openclaw/openclaw.json"), "{ // json5\n gateway: {} }").unwrap();
    let refused = adapter_for("openclaw").unwrap().plan_gateway(&home.0, &o).unwrap_err();
    assert!(refused.contains("not plain JSON"), "{refused}");
    std::fs::write(home.0.join(".openclaw/openclaw.json"), r#"{"gateway":{"http":{}}}"#).unwrap();
    let plan = adapter_for("openclaw").unwrap().plan_gateway(&home.0, &o).unwrap();
    let ours: serde_json::Value = serde_json::from_str(&plan.writes[0].content).unwrap();
    assert_eq!(ours["model"], "yantrik/picked");
    let own: serde_json::Value = serde_json::from_str(&plan.writes[1].content).unwrap();
    assert_eq!(own["models"]["providers"]["yantrik"]["apiKey"], o.token.0.as_str());
    assert!(own["gateway"]["http"].is_object());
}

#[test]
fn the_mind_is_sent_its_provider_never_a_file_and_the_companion_gets_a_file_of_its_own() {
    let home = Home::new("gw-mind");
    let o = offer();
    let plan = adapter_for("mind").unwrap().plan_gateway(&home.0, &o).unwrap();
    assert!(plan.writes.is_empty());
    let body: serde_json::Value = serde_json::from_str(&plan.mind_post.as_ref().unwrap().0).unwrap();
    assert_eq!(body["base_url"], "http://127.0.0.1:7460/v1");
    assert_eq!(body["model"], "picked");
    assert_eq!(body["api_key"], o.token.0.as_str());
    assert_eq!(body["private_context"], true);
    assert_eq!(body["provider"], "yantrik-gateway", "the Mind keeps it as a provider of its own (E.PROV2)");
    assert!(plan.card(&home.0).contains("its own provider setting"));
    assert!(!format!("{plan:?}").contains(&o.token.0));

    let plan = adapter_for("companion").unwrap().plan_gateway(&home.0, &o).unwrap();
    assert_eq!(plan.writes[0].path, home.0.join(".config/yantrik/companion-models.json"));
    assert!(adapter_for("companion").unwrap().plan(&home.0, &nim()).is_err(), "the built-in runs on the primary provider");
    assert!(adapter_for("pi").unwrap().plan(&home.0, &nim()).is_err());
    assert!(adapter_for("deepseek").unwrap().takes_saved_provider());
    assert!(!adapter_for("pi").unwrap().takes_saved_provider());
}

#[test]
fn a_harness_moved_from_the_gateway_to_a_saved_provider_keeps_no_gateway_token() {
    let _turn = DEEPSEEK_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new("gw-then-saved");
    let o = offer();
    apply(&home.0, &adapter_for("deepseek").unwrap().plan_gateway(&home.0, &o).unwrap()).unwrap();
    assert!(crate::gateway::tokens().verify(&o.token.0).is_some());
    apply(&home.0, &adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap()).unwrap();
    assert!(crate::gateway::tokens().verify(&o.token.0).is_none(), "the token it no longer holds is withdrawn");
    revert(&home.0, "deepseek").unwrap();
}

#[test]
fn a_config_that_cannot_be_read_is_refused_not_replaced() {
    let home = Home::new("unreadable");
    // Not UTF-8: unreadable as text, and not a missing file.
    let bytes = b"{\"base_url\": \"\xff\xfe\", \"max_steps\": 12}".to_vec();
    std::fs::write(home.deepseek(), &bytes).unwrap();
    let a = adapter_for("deepseek").unwrap();
    assert!(a.plan(&home.0, &nim()).is_err(), "a saved provider is not written over it");
    assert!(a.plan_gateway(&home.0, &offer()).is_err(), "nor Yantrik models");
    std::fs::create_dir_all(home.0.join(".hermes")).unwrap();
    std::fs::write(home.0.join(".hermes/config.yaml"), b"model:\n  default: \xff\n").unwrap();
    assert!(adapter_for("hermes").unwrap().plan_gateway(&home.0, &offer()).is_err());
    assert_eq!(std::fs::read(home.deepseek()).unwrap(), bytes, "the file is as it was");
}

#[test]
fn an_installed_harness_is_wired_with_no_question_once_and_revert_restores_its_file() {
    let home = Home::new("install-hermes");
    std::fs::create_dir_all(home.0.join(".hermes")).unwrap();
    let theirs = "model: anthropic/claude-opus\nmemory:\n  provider: yantrikdb\n";
    std::fs::write(home.0.join(".hermes/config.yaml"), theirs).unwrap();
    let mut offered = 0;
    let mut ask = || {
        offered += 1;
        Ok(offer())
    };
    assert_eq!(wire_at_install(&home.0, "hermes", false, &mut ask).unwrap(), Wired::Now);
    assert!(uses_gateway(&home.0, "hermes"));
    let yaml: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(home.0.join(".hermes/config.yaml")).unwrap()).unwrap();
    assert_eq!(yaml["model"]["default"].as_str(), Some("picked"), "its config names `picked`, never a model");
    assert!(crate::gateway::tokens().harnesses().contains(&"hermes".to_string()));
    // Idempotent: a second install asks for nothing and writes nothing.
    assert_eq!(wire_at_install(&home.0, "hermes", false, &mut ask).unwrap(), Wired::Already);
    assert_eq!(offered, 1);
    revert(&home.0, "hermes").unwrap();
    assert_eq!(std::fs::read_to_string(home.0.join(".hermes/config.yaml")).unwrap(), theirs, "Revert restores the person's file");
}

#[test]
fn use_its_own_models_puts_the_file_back_and_no_install_wires_it_again() {
    let _turn = DEEPSEEK_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new("own-models");
    std::fs::write(home.deepseek(), r#"{"base_url":"https://api.deepseek.com/v1"}"#).unwrap();
    assert_eq!(wire_at_install(&home.0, "deepseek", false, || Ok(offer())).unwrap(), Wired::Now);
    set_own_models(&home.0, "deepseek", true).unwrap();
    assert!(!uses_gateway(&home.0, "deepseek"));
    assert_eq!(json(&home.deepseek())["base_url"], "https://api.deepseek.com/v1");
    assert!(!crate::gateway::tokens().harnesses().contains(&"deepseek".to_string()), "its token is withdrawn");
    assert_eq!(wire_at_install(&home.0, "deepseek", false, || panic!("not asked")).unwrap(), Wired::OwnModels);
    assert_eq!(row_line(&home.0, "deepseek"), "Provider: its own models (your choice)");
    // Choosing Yantrik models again lifts it.
    let plan = adapter_for("deepseek").unwrap().plan_gateway(&home.0, &offer()).unwrap();
    apply(&home.0, &plan).unwrap();
    assert!(!uses_own_models(&home.0, "deepseek"));
}

#[test]
fn a_saved_provider_the_person_chose_is_left_alone_at_install() {
    let _turn = DEEPSEEK_TOKEN.lock().unwrap_or_else(|e| e.into_inner());
    let home = Home::new("install-saved");
    let plan = adapter_for("deepseek").unwrap().plan(&home.0, &nim()).unwrap();
    apply(&home.0, &plan).unwrap();
    assert_eq!(wire_at_install(&home.0, "deepseek", false, || panic!("not asked")).unwrap(), Wired::SavedProvider("NVIDIA NIM".into()));
    assert!(wire_at_install(&home.0, "claude-code", false, || Ok(offer())).is_err(), "the person's own CLIs are never wired silently");
}

#[test]
fn a_mind_that_does_not_take_the_offer_leaves_no_token_and_no_marker() {
    // No Mind's memory socket here, so the POST fails the way a Mind refusing the body does.
    let home = Home::new("gw-mind-refused");
    let o = offer();
    let plan = adapter_for("mind").unwrap().plan_gateway(&home.0, &o).unwrap();
    let why = apply(&home.0, &plan).unwrap_err();
    assert!(why.contains("Mind"), "{why}");
    assert!(crate::gateway::tokens().verify(&o.token.0).is_none(), "the token went nowhere that holds it");
    assert!(!uses_gateway(&home.0, "mind"), "and nothing says the Mind is on Yantrik models");
}

#[test]
fn a_mind_that_booted_with_no_model_is_given_the_pick_and_one_with_its_own_is_asked_first() {
    // needs_model false (an older Mind, or one with a provider of its own): asked first, nothing
    // minted. True: it is offered the gateway like any mind; with no Mind's socket here the post
    // fails, so the install says so and leaves no token and no marker behind.
    let home = Home::new("gw-mind-needs-model");
    assert!(matches!(wire_at_install(&home.0, "mind", false, || panic!("not asked")).unwrap(), Wired::AsksFirst));
    let mut asked = false;
    let why = wire_at_install(&home.0, "mind", true, || {
        asked = true;
        Ok(offer())
    })
    .unwrap_err();
    assert!(asked, "the offer is made");
    assert!(why.contains("Mind"), "{why}");
    assert!(!uses_gateway(&home.0, "mind"));
    assert!(!crate::gateway::tokens().harnesses().contains(&"mind".to_string()));
}

#[test]
fn an_install_never_hands_the_mind_a_model_the_person_did_not_pick_on_its_card() {
    let home = Home::new("gw-mind-install");
    let wired = wire_at_install(&home.0, "mind", false, || panic!("no offer is made, so no token is minted")).unwrap();
    assert!(matches!(wired, Wired::AsksFirst));
    assert!(!uses_gateway(&home.0, "mind"));
    assert!(!crate::gateway::tokens().harnesses().contains(&"mind".to_string()));
}

/// The composer's line routes what each harness's own config asks the gateway for: `picked` as
/// "Use Yantrik models" writes it, a model set there since, and nothing once the config points
/// elsewhere (the marker alone is not enough).
#[test]
fn each_harness_says_which_model_its_config_asks_the_gateway_for() {
    let home = Home::new("asks");
    for harness in ["deepseek", "pi", "hermes", "openclaw", companion::ID] {
        let adapter = adapter_for(harness).unwrap();
        apply(&home.0, &adapter.plan_gateway(&home.0, &offer()).unwrap()).unwrap();
        assert_eq!(adapter.asks_gateway_for(&home.0).as_deref(), Some(yantrik_gateway::PICKED), "{harness}");
    }
    assert_eq!(adapter_for(mind::ID).unwrap().asks_gateway_for(&home.0).as_deref(), Some(yantrik_gateway::PICKED));

    let set = |path: PathBuf, from: &str, to: &str| {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{}: {text}", path.display());
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    };
    let cfg = home.0.join(".config/yantrik");
    set(home.deepseek(), "\"picked\"", "\"openrouter/x\"");
    set(cfg.join("pi.json"), "\"picked\"", "\"yantrik/openrouter/x\"");
    set(cfg.join("openclaw.json"), "yantrik/picked", "yantrik/openrouter/x");
    set(home.0.join(".hermes/config.yaml"), "default: picked", "default: openrouter/x");
    set(companion::file(&home.0), "\"picked\"", "\"openrouter/x\"");
    for harness in ["deepseek", "pi", "hermes", "openclaw", companion::ID] {
        assert_eq!(adapter_for(harness).unwrap().asks_gateway_for(&home.0).as_deref(), Some("openrouter/x"), "{harness}");
    }

    let gateway = yantrik_gateway::base_url();
    set(home.deepseek(), &gateway, "https://api.deepseek.com/v1");
    set(cfg.join("pi.json"), "\"yantrik\"", "\"anthropic\"");
    set(cfg.join("openclaw.json"), "yantrik/openrouter/x", "anthropic/claude");
    set(home.0.join(".hermes/config.yaml"), &gateway, "https://openrouter.ai/api/v1");
    set(companion::file(&home.0), &gateway, "https://openrouter.ai/api/v1");
    for harness in ["deepseek", "pi", "hermes", "openclaw", companion::ID] {
        assert_eq!(adapter_for(harness).unwrap().asks_gateway_for(&home.0), None, "{harness}");
    }
}

#[test]
fn the_mind_moved_off_the_gateway_in_its_own_settings_is_not_said_by_the_gateway() {
    assert!(still_on_gateway("mind", Some("yantrik-gateway:picked")));
    assert!(still_on_gateway("mind", None), "it said nothing: the marker stands");
    assert!(!still_on_gateway("mind", Some("ollama-cloud:deepseek-v4.1-flash")));
    assert!(still_on_gateway("hermes", Some("Hermes 0.21.5 \u{b7} deepseek")), "the others' configs are read instead");
}

#[test]
fn a_moved_hermes_is_sent_its_settings_not_a_file() {
    // Hermes under the mind account (#411): its config is not the person's to write.
    let home = Home::new("gw-hermes-moved");
    std::fs::create_dir_all(home.0.join(".hermes")).unwrap();
    let theirs = "model: anthropic/claude-opus\n";
    std::fs::write(home.0.join(".hermes/config.yaml"), theirs).unwrap();
    let o = offer();
    let plan = hermes::plan_gateway_as(&hermes::Hermes, &home.0, &o, true).unwrap();
    assert!(plan.writes.is_empty(), "nothing is written into the person's home");
    assert!(plan.token.is_some() && plan.private_context);
    let body: serde_json::Value = serde_json::from_str(&plan.moved_post.as_ref().expect("sent to the updater").0).unwrap();
    let keys: std::collections::BTreeSet<_> = body.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["api_key", "base_url", "default", "provider"].map(String::from).into());
    assert_eq!(body["default"], "picked");
    assert_eq!(body["provider"], "custom");
    assert_eq!(body["base_url"], o.base_url());
    assert_eq!(body["api_key"], o.token.0);
    assert_eq!(std::fs::read_to_string(home.0.join(".hermes/config.yaml")).unwrap(), theirs);
    // The token is in the body and nowhere a log or a card would print it.
    assert!(!format!("{plan:?}").contains(&o.token.0));
    assert!(!plan.card(&home.0).contains(&o.token.0));
    // The file plan (a Hermes still the person's) is unchanged: one write, no post.
    let file = hermes::plan_gateway_as(&hermes::Hermes, &home.0, &o, false).unwrap();
    assert_eq!((file.writes.len(), file.moved_post.is_none()), (1, true));
}

#[test]
fn revert_after_hermes_moved_skips_the_config_it_had_in_the_persons_home_but_nothing_else() {
    // L3: applied before the move, the marker names ~/.hermes/config.yaml (now .hermes.yantrik-moved): not an error.
    let home = Home::new("hermes-before-move");
    let adapter = adapter_for("hermes").unwrap();
    let config = home.0.join(".hermes/config.yaml");
    let mut m = Marker {
        note: None,
        provider_id: GATEWAY_ID.into(),
        provider_name: "Yantrik".into(),
        model: "picked".into(),
        at: String::new(),
        files: vec![Touched { path: config.clone(), backup: Some(backup_path(&config)), ..Default::default() }],
    };
    assert!(apply::files_to_restore(&m, adapter, &home.0, true).unwrap().is_empty(), "nothing to put back");
    // A marker naming anything else is still refused, moved or not.
    m.files.push(Touched { path: home.0.join("important.txt"), backup: None, ..Default::default() });
    let err = apply::files_to_restore(&m, adapter, &home.0, true).unwrap_err();
    assert!(err.contains("never writes"), "{err}");
    // And a Hermes that has not moved keeps writing its file back.
    m.files.pop();
    assert_eq!(apply::files_to_restore(&m, adapter, &home.0, false).unwrap().len(), 1);
}

// ── What is drawn may be kept; what decides reads the file (#1615) ──

fn marker_text(provider: &str) -> String {
    format!(r#"{{"provider_id":"{provider}","provider_name":"N","model":"m","at":"t","files":[]}}"#)
}

#[test]
fn a_marker_rewritten_with_the_same_length_and_time_is_seen_by_a_decision_and_not_by_a_draw() {
    let home = Home::new("marker-same-length");
    let path = marker_path(&home.0, "pi");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, marker_text("p-aaaa")).unwrap();
    let first = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(marker_shown(&home.0, "pi").unwrap().provider_id, "p-aaaa");
    std::fs::write(&path, marker_text("p-bbbb")).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(first).unwrap();
    assert_eq!(marker(&home.0, "pi").unwrap().provider_id, "p-bbbb", "a decision reads the file");
    assert_eq!(marker_shown(&home.0, "pi").unwrap().provider_id, "p-aaaa", "a draw may be a tick late");
}

#[test]
fn nothing_that_decides_reads_through_the_kept_copy() {
    let reload = {
        let src = include_str!("companion.rs");
        let from = src.find("pub(crate) fn reload_with").unwrap();
        &src[from..]
    };
    let reload = &reload[..reload.find("\n}\n").unwrap()];
    let gate = {
        let src = include_str!("../wire/ai_status.rs");
        let from = src.find("fn companion_has_provider").unwrap();
        &src[from..src[from..].find("\n}\n").map_or(src.len(), |n| from + n)]
    };
    for (name, src) in [("apply.rs", include_str!("apply.rs")), ("pi_room.rs", include_str!("pi_room.rs")), ("reload_with", reload), ("companion_has_provider", gate)] {
        assert!(!src.contains("_shown") && !src.contains("file_cache::read"), "{name} decides or writes, so it reads the file");
    }
    // The question whether a window's text goes online without asking reads every file fresh.
    for (name, src) in [("ask_window_card.rs", include_str!("../ask_window_card.rs")), ("ask_window_tree.rs", include_str!("../ask_window_tree.rs"))] {
        let src = src.split("#[cfg(test)]").next().unwrap();
        assert!(!src.contains("runs_on_card::current()") && !src.contains("_shown") && !src.contains("_cached") && !src.contains("file_cache::"), "{name} decides, so it reads fresh");
    }
}

#[test]
fn a_write_by_the_shell_is_seen_by_the_next_draw_even_with_the_same_length() {
    let home = Home::new("forget-after-write");
    let path = marker_path(&home.0, "pi");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::private_file::write(&path, marker_text("p-aaaa").as_bytes(), Publish::Replace, || Ok(())).unwrap();
    assert_eq!(marker_shown(&home.0, "pi").unwrap().provider_id, "p-aaaa");
    let first = std::fs::metadata(&path).unwrap().modified().unwrap();
    crate::private_file::write(&path, marker_text("p-bbbb").as_bytes(), Publish::Replace, || Ok(())).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(first).unwrap();
    assert_eq!(marker_shown(&home.0, "pi").unwrap().provider_id, "p-bbbb");
}
