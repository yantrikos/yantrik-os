use std::collections::BTreeSet;

use yantrik_gateway::log::Call;
use yantrik_ml::provider::pool::tiers::FREE_TIERS;

use super::attach;
use super::choices::Choices;
use super::menu::{caps_words, mind_rows, model_rows, MindSeen};
use super::status::{judge, Fix, Input, Outcome, Probe};
use crate::ai_accounts::account::accounts;
use crate::ai_accounts::consent::Consent;
use crate::ai_accounts::models::build;
use crate::ai_accounts::store::Catalogue;
use crate::harness_catalogue::State;
use crate::wire::provider_models::ListedModel;
use crate::wire::settings::ProviderStoreEntry;

pub(super) fn mind(id: &str, on_gateway: bool, private_context: bool) -> MindSeen {
    MindSeen { id: id.into(), name: id.to_uppercase(), attached: true, active: true, state: String::new(), on_gateway, private_context, builtin_runs_on: None, request_need: 0 }
}

pub(super) fn fixture() -> (Catalogue, Vec<crate::ai_accounts::account::Account>) {
    let saved = vec![
        ProviderStoreEntry {
            id: "a1".into(),
            name: "OpenAI".into(),
            provider_type: "openai".into(),
            base_url: "https://api.openai.com/v1".into(),
            api_key: Some("sk-x".into()),
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "bearer".into(),
            is_primary: false,
            is_fallback: false,
            model: String::new(),
        },
        ProviderStoreEntry {
            id: "a2".into(),
            name: "Home".into(),
            // This fixture offers only a compatible list. A private Ollama
            // model also needs a native answer (tested below).
            provider_type: "vllm".into(),
            base_url: "http://127.0.0.1:8000/v1".into(),
            api_key: None,
            api_key_ref: None,
            unmigrated_key: None,
            auth_type: "none".into(),
            is_primary: false,
            is_fallback: false,
            model: String::new(),
        },
    ];
    let kept: BTreeSet<String> = ["groq".to_string()].into_iter().collect();
    let list = accounts(&saved, FREE_TIERS, &kept, &BTreeSet::new());
    let listed = |ids: &[&str]| ids.iter().map(|i| ListedModel { id: i.to_string(), name: i.to_string(), size_bytes: 0, remote: false, native: false }).collect::<Vec<_>>();
    let catalogue = Catalogue {
        accounts: vec![
            build(&list[0], FREE_TIERS, Some(Ok(listed(&["o4-mini", "gpt-4o"])))),
            build(&list[1], FREE_TIERS, Some(Ok(listed(&["qwen3:8b"])))),
            build(list.iter().find(|a| a.id == "free-groq").unwrap(), FREE_TIERS, None),
            build(list.iter().find(|a| a.id == "free-kilo").unwrap(), FREE_TIERS, None),
        ],
        at: 0,
    };
    (catalogue, list)
}

#[test]
fn the_mind_menu_puts_the_answering_mind_first_and_says_what_the_others_need() {
    let mut minds = vec![mind("pi", true, false), mind("mind", false, true), mind("hermes", false, true)];
    minds[0].active = false;
    minds[2].attached = false;
    minds[2].active = false;
    minds[2].state = State::NotInstalled.key().into();
    let rows = mind_rows(&minds, |_| false);
    assert_eq!(rows[0].id, "mind");
    assert!(rows[0].current && rows[0].words.contains("its own models"));
    assert_eq!(rows[1].words, "ready · Yantrik models");
    assert!(!rows[2].selectable && rows[2].words.starts_with("not installed"));
}

#[test]
fn the_model_menu_groups_by_account_lists_recent_first_and_searches() {
    let (catalogue, accounts) = fixture();
    let pi = mind("pi", true, false);
    let rows = model_rows(&pi, &catalogue, &accounts, &Consent::default(), false, "openai/o4-mini", &["free-groq/openai/gpt-oss-120b".to_string()], "");
    let headers: Vec<&str> = rows.iter().filter(|r| r.kind == "header").map(|r| r.name.as_str()).collect();
    assert_eq!(headers, ["RECENT", "OPENAI", "HOME", "GROQ (FREE)", "KILO GATEWAY (FREE)"]);
    assert_eq!(rows[1].id, "free-groq/openai/gpt-oss-120b", "the recent pick comes first");
    assert!(rows.iter().any(|r| r.id == "openai/o4-mini" && r.current));
    assert!(rows.iter().all(|r| !r.disabled), "a mind that sends no private context may use any");
    let found = model_rows(&pi, &catalogue, &accounts, &Consent::default(), false, "", &[], "qwen 8b");
    let ids: Vec<&str> = found.iter().filter(|r| r.kind == "model").map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["home/qwen3:8b"]);
    let none = model_rows(&pi, &catalogue, &accounts, &Consent::default(), false, "", &[], "zzz");
    assert!(none.iter().any(|r| r.kind == "note" && r.name.contains("zzz")));
}

#[test]
fn origin_review_an_ollama_alias_only_becomes_private_after_its_native_listing() {
    let _home = crate::test_home::Home::new("picker_origin");
    let (mut catalogue, mut accounts) = fixture();
    let home = accounts.iter_mut().find(|a| a.id == "home").unwrap();
    home.provider_type = "ollama".into();
    home.base_url = "http://127.0.0.1:11434".into();
    let home = home.clone();
    for (body, private) in [(r#"{"data":[{"id":"qwen3:8b"}]}"#, false), (r#"{"models":[{"name":"qwen3:8b"}]}"#, true)] {
        catalogue.accounts[1] = build(&home, &[], Some(crate::wire::provider_models::parse_models(body)));
        crate::ai_accounts::set_listing_for_test(accounts.clone(), catalogue.clone());
        let rows = model_rows(&mind("mind", true, true), &catalogue, &accounts, &Consent::default(), true, "", &[], "");
        assert_eq!(!rows.iter().find(|r| r.id == "home/qwen3:8b").unwrap().disabled, private);
    }
    crate::ai_accounts::set_listing_for_test(vec![], Default::default());
}

#[test]
fn models_a_mind_cannot_use_are_disabled_with_the_reason() {
    let (catalogue, accounts) = fixture();
    let the_mind = mind("mind", true, true);
    let rows = model_rows(&the_mind, &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    let o4 = rows.iter().find(|r| r.id == "openai/o4-mini").unwrap();
    assert!(o4.disabled && o4.reason == "Set up a private lane, or allow sharing with OpenAI in AI accounts.", "{}", o4.reason);
    let home = rows.iter().find(|r| r.id == "home/qwen3:8b").unwrap();
    assert!(!home.disabled, "a model on this network takes private context");
    let groq = rows.iter().find(|r| r.id.starts_with("free-groq/")).unwrap();
    assert!(groq.disabled && groq.reason.contains("allow sharing with Groq"), "{}", groq.reason);
    // Shared, or kept on this computer through the private lane: usable either way.
    use crate::ai_accounts::consent::Sharing;
    let allowed = Consent { sharing: [("openai".to_string(), Sharing::Share), ("free-groq".to_string(), Sharing::Lane)].into_iter().collect(), ..Consent::default() };
    let rows = model_rows(&the_mind, &catalogue, &accounts, &allowed, false, "", &[], "");
    assert!(!rows.iter().find(|r| r.id == "openai/o4-mini").unwrap().disabled);
    assert!(!rows.iter().find(|r| r.id.starts_with("free-groq/")).unwrap().disabled);
    let kilo = rows.iter().find(|r| r.id.starts_with("free-kilo/")).unwrap();
    assert!(kilo.disabled, "no choice made and no default: Off");
    let shared_by_default = Consent { default: Some(Sharing::Share), ..Consent::default() };
    let rows = model_rows(&the_mind, &catalogue, &accounts, &shared_by_default, false, "", &[], "");
    assert!(rows.iter().filter(|r| r.kind == "model").all(|r| !r.disabled), "agreed at onboarding: every account is usable");
    // Private mode: only what is on this network.
    let rows = model_rows(&mind("pi", true, false), &catalogue, &accounts, &allowed, true, "", &[], "");
    assert!(rows.iter().find(|r| r.id == "openai/o4-mini").unwrap().reason.starts_with("Private mode"));
    // Its own models: every model says how to change that.
    let rows = model_rows(&mind("hermes", false, true), &catalogue, &accounts, &allowed, false, "", &[], "");
    assert!(rows[0].kind == "note" && rows[0].name.contains("uses its own models"));
    assert!(rows.iter().filter(|r| r.kind == "model").all(|r| r.disabled && r.reason.contains("Use Yantrik models")));
    assert_eq!(caps_words(&catalogue.find("openai/o4-mini").unwrap().caps), "thinks · 200K context");
}

#[test]
fn pressing_a_disabled_row_opens_the_screen_its_typed_fix_names() {
    use super::{section_for_fix, AI_SECTION, HARNESSES_SECTION};
    use crate::picker::menu::{FIX_AI_ACCOUNTS, FIX_MINDS};
    assert_eq!(section_for_fix(FIX_AI_ACCOUNTS), Some(AI_SECTION));
    assert_eq!(section_for_fix(FIX_MINDS), Some(HARNESSES_SECTION));
    assert_eq!(section_for_fix(""), None, "Private mode: a press goes nowhere, no screen here fixes it");
    assert_eq!(section_for_fix("a sentence"), None, "prose is never a route");
    // The rows carry the id, whatever their words say.
    let (catalogue, accounts) = fixture();
    let rows = model_rows(&mind("mind", true, true), &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    assert!(rows.iter().filter(|r| r.disabled).all(|r| section_for_fix(r.fix) == Some(AI_SECTION)), "fresh install: every greyed row leads to AI accounts");
    let rows = model_rows(&mind("hermes", false, true), &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    assert!(rows.iter().filter(|r| r.disabled).all(|r| section_for_fix(r.fix) == Some(HARNESSES_SECTION)), "its own models: every greyed row leads to Minds");
    let rows = model_rows(&mind("pi", true, false), &catalogue, &accounts, &Consent::default(), true, "", &[], "");
    assert!(rows.iter().filter(|r| r.disabled).all(|r| r.fix.is_empty()), "Private mode presses nowhere");
    // A lane already kept: the per-row sentence no longer offers to set one up.
    let lane = Consent { lane: Some("home/qwen3:8b".into()), ..Consent::default() };
    let rows = model_rows(&mind("mind", true, true), &catalogue, &accounts, &lane, false, "", &[], "");
    let o4 = rows.iter().find(|r| r.id == "openai/o4-mini").unwrap();
    assert!(o4.disabled && !o4.reason.contains("Set up a private lane") && o4.reason.contains("Allow sharing with OpenAI"), "{}", o4.reason);
}

#[test]
fn a_pick_is_one_for_every_mind_effort_per_mind_and_recent_first() {
    let mut c = Choices::default();
    c.pick_model("pi", "openai/o4-mini");
    c.pick_model("mind", "home/qwen3:8b");
    c.pick_effort("pi", "high");
    c.pick_model("pi", "openai/o4-mini");
    assert_eq!(c.of("pi").model, "openai/o4-mini");
    assert_eq!(c.of("pi").effort, "high");
    assert_eq!(c.of("mind").model, "openai/o4-mini", "one pick for every mind");
    assert_eq!(c.of("mind").effort, "", "effort is each mind's own");
    assert_eq!(c.recent, ["openai/o4-mini", "home/qwen3:8b"], "no repeats, newest first");
    assert_eq!(c.of("nobody").model, "openai/o4-mini");
    let dir = std::env::temp_dir().join(format!("picker-{}", std::process::id()));
    let path = dir.join("picker.json");
    super::choices::save(&path, &c).unwrap();
    assert_eq!(super::choices::load(&path), c);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_handed_over_file_carries_its_provenance_its_hash_and_small_content() {
    let dir = std::env::temp_dir().join(format!("attach-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("plan.md");
    std::fs::write(&small, b"hello").unwrap();
    let big = dir.join("big.bin");
    std::fs::write(&big, vec![0u8; (attach::INLINE_EACH + 1) as usize]).unwrap();
    let mut left = attach::INLINE_TOTAL;
    let a = attach::read(&small, "lens", "2026-10-06T10:00:00Z", &mut left).unwrap();
    assert_eq!((a.handed_over_by.as_str(), a.via.as_str()), ("person", "lens"));
    assert_eq!(a.sha256, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
    assert_eq!(a.content_b64, "aGVsbG8=");
    assert_eq!((a.mime.as_str(), a.size), ("text/markdown", 5));
    assert_eq!(left, attach::INLINE_TOTAL - 5);
    let b = attach::read(&big, "lens", "now", &mut left).unwrap();
    assert!(b.content_b64.is_empty(), "over 1 MiB: the path and the hash, not the content");
    let mut spent = 0;
    assert!(attach::read(&small, "lens", "now", &mut spent).unwrap().content_b64.is_empty(), "the message's allowance is spent");
    assert!(attach::read(&dir, "lens", "now", &mut left).is_err(), "a folder is not handed over");
    assert_eq!(attach::dropped_paths("file:///home/p/My%20Notes.md\r\n# comment\nrelative.txt\n/tmp/x"), [std::path::PathBuf::from("/home/p/My Notes.md"), "/tmp/x".into()]);
    let listed = attach::list(&dir).unwrap();
    assert_eq!(listed.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["big.bin", "plan.md"]);
    assert_eq!(attach::resolve_dir(&format!("{}/..", dir.display()), &dir), std::fs::canonicalize(std::env::temp_dir()).unwrap());
    assert_eq!(attach::resolve_dir("/no/such/place", &dir), dir);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_is_read_no_further_than_its_size_and_never_a_fifo() {
    // /proc says 0 bytes and holds more: before, all of it went inline past the caps, and the
    // allowance underflowed.
    let mut left = 10;
    let proc_file = std::path::Path::new("/proc/self/status");
    match attach::read(proc_file, "lens", "now", &mut left) {
        Ok(a) => assert!(base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &a.content_b64).unwrap().len() as u64 <= a.size),
        Err(why) => assert!(why.contains("changed while it was read"), "{why}"),
    }
    assert!(left <= 10);
    let dir = std::env::temp_dir().join(format!("attach-fifo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success());
    if made {
        // Refused, and at once: nothing is waiting on the other end.
        assert!(attach::read(&fifo, "lens", "now", &mut left).is_err());
    }
    let _ = std::fs::remove_dir_all(dir);
}

fn call(at: i64, status: u16, outcome: &str) -> Call {
    Call { at, rid: 0, harness: "pi".into(), account: "openai".into(), model: "o4-mini".into(), effort: None, status, outcome: outcome.into(), prompt_tokens: 0, completion_tokens: 0, ms: 1, lane_for: None, dropped: Vec::new(), waited_ms: 0, asked: None, shrunk: None, counted: None, limit: None, moved_from: None, moved_why: None, moved_via: None, resent_why: None, class: None, paced: None, cached_tokens: 0 }
}

fn answer(called_at: Option<i64>) -> Option<crate::answering::Answer> {
    Some(crate::answering::Answer { account_id: "openai".into(), account: "OpenAI".into(), model: "o4-mini".into(), lane: false, called_at, moved: None })
}

#[test]
fn connected_is_said_only_after_a_real_call_or_a_probe() {
    let base = Input { now: 1_000, on_gateway: true, answer: answer(None), ..Input::default() };
    let s = judge(&base);
    assert_eq!((s.state, s.words.as_str()), ("checking", "will send to OpenAI · o4-mini"), "configured is not connected, and says only where it will go");
    let s = judge(&Input { last_call: Some(call(990, 200, "")), answer: answer(Some(990)), ..base.clone() });
    assert_eq!((s.state, s.words.as_str(), s.fix), ("connected", "answering · OpenAI · o4-mini", Fix::None));
    let s = judge(&Input { probe: Some(Probe { at: 950, outcome: Outcome::Ok }), ..base.clone() });
    assert_eq!(s.state, "connected");
    let stale = judge(&Input { probe: Some(Probe { at: 100, outcome: Outcome::Ok }), ..base.clone() });
    assert_eq!(stale.state, "checking", "a probe goes stale and is asked again");
    let s = judge(&Input { last_call: Some(call(990, 401, "upstream_401")), ..base.clone() });
    assert_eq!((s.state, s.fix), ("key-missing", Fix::AddKey));
    let s = judge(&Input { last_call: Some(call(990, 502, "unreachable")), ..base.clone() });
    assert_eq!((s.state, s.fix), ("unreachable", Fix::Retry));
    let s = judge(&Input { last_call: Some(call(990, 403, "private_context_not_shared")), ..base.clone() });
    assert_eq!((s.state, s.fix), ("not-allowed", Fix::Allow));
    let s = judge(&Input { probe: Some(Probe { at: 990, outcome: Outcome::KeyMissing }), ..base.clone() });
    assert_eq!(s.words, "key missing");
    let s = judge(&Input { gateway_down: Some("127.0.0.1:7460 is in use".into()), ..base.clone() });
    assert_eq!(s.state, "unreachable");
    // A tier switched Off is said so, with a fix that turns it on; it is not "gone" and no key is asked for.
    let s = judge(&Input { last_call: Some(call(990, 403, "tier_off")), ..base.clone() });
    assert_eq!((s.state, s.words.as_str(), s.fix), ("not-allowed", "switched off · turn it on in Free AI accounts", Fix::TurnOn));
    let s = judge(&Input { probe: Some(Probe { at: 990, outcome: Outcome::SwitchedOff }), ..base.clone() });
    assert_eq!((s.words.as_str(), s.fix), ("switched off · turn it on in Free AI accounts", Fix::TurnOn));
    // Keys not read yet is not "key missing".
    let s = judge(&Input { last_call: Some(call(990, 503, "keys_not_known_yet")), ..base.clone() });
    assert_eq!((s.state, s.fix), ("checking", Fix::None));
    let s = judge(&Input { last_call: Some(call(990, 404, "account_not_found")), ..base.clone() });
    assert_eq!(s.words, "not set up · that account is gone");
    let s = judge(&Input { answer: None, ..base.clone() });
    assert_eq!((s.state, s.fix), ("not-set-up", Fix::AddKey));
    // A call for another model says nothing about this one.
    let mut other = call(990, 200, "");
    other.model = "gpt-4o".into();
    assert_eq!(judge(&Input { last_call: Some(other), ..base.clone() }).state, "checking");
}

#[test]
fn a_pick_that_has_gone_says_so_and_the_one_press_is_pick_again() {
    let base = Input { now: 1_000, on_gateway: true, answer: answer(None), ..Input::default() };
    let sentence = "Your pick, qwen3.5:27b, isn't offered by any of your accounts any more. Hermes is using your default, OpenAI · o4-mini.";
    let s = judge(&Input { fallback: Some(sentence.into()), ..base.clone() });
    assert_eq!((s.state, s.words.as_str(), s.fix), ("pick-gone", sentence, Fix::PickAgain));
    assert_eq!(Fix::PickAgain.label(), "Pick again");
    // No default to use: the gateway refuses, and the panel says that instead of "checking".
    let refusal = yantrik_gateway::Refusal::new(404, "pick_gone", "Your pick, qwen3.5:27b, isn't offered by any of your accounts any more. You have no default pick, so Hermes waits until you pick again.");
    let s = judge(&Input { answer: None, refusal: Some(refusal.clone()), ..base });
    assert_eq!((s.state, s.words.as_str(), s.fix), ("pick-gone", refusal.message.as_str(), Fix::PickAgain));
}

#[test]
fn a_mind_with_its_own_models_is_connected_only_once_it_answered() {
    let own = Input { now: 1_000, on_gateway: false, ..Input::default() };
    let s = judge(&own);
    assert_eq!((s.state, s.words.as_str(), s.fix), ("own", "uses its own models", Fix::SetUp));
    let s = judge(&Input { own_answered_at: Some(900), own_model: "kimi-k3".into(), ..own.clone() });
    assert_eq!(s.words, "connected · kimi-k3");
    assert_eq!(judge(&Input { own_answered_at: Some(1), ..own }).state, "own", "long ago is not now");
}

/// The list said "answering" and "ready" of minds whose keys were locked, beside a chip that said Unlock (VM 543, 27 December).
#[test]
fn a_mind_whose_key_is_locked_is_not_listed_as_answering_or_ready() {
    let mut minds = vec![mind("companion", true, true), mind("mind", true, true), mind("home", true, true), mind("hermes", false, true)];
    minds.iter_mut().skip(1).for_each(|m| m.active = false);
    minds[3].attached = false;
    minds[3].state = State::NotInstalled.key().into();
    let rows = mind_rows(&minds, |id| id != "home");
    let words = |id: &str| rows.iter().find(|r| r.id == id).map(|r| (r.words.as_str(), r.selectable)).unwrap();
    assert_eq!(words("companion"), ("your keys are locked", true));
    assert_eq!(words("mind"), ("your keys are locked", true));
    assert_eq!(words("home"), ("ready · Yantrik models", true), "a mind that needs no key");
    assert_eq!(words("hermes"), ("not installed · set it up in Settings", false), "what it needs first");
}

/// 13 Oct: the composer and the mind panel said "Yantrik Companion · uses its own models" while the
/// companion answered from the endpoint the first run had just put it on. The built-in companion's
/// provider is the desktop's own configuration, and every label says it.
#[test]
fn the_built_in_companion_says_what_it_runs_on_never_its_own_models() {
    let line = "192.168.1.5:8080 · qwen3.8-flash".to_string();
    let companion = MindSeen { name: "Yantrik Companion".into(), builtin_runs_on: Some(line.clone()), ..mind("companion", false, true) };
    let rows = mind_rows(std::slice::from_ref(&companion), |_| false);
    assert_eq!(rows[0].words, format!("answering · {line}"));
    assert_eq!(companion.runs_on_words(), line);
    let (catalogue, accounts) = fixture();
    let notes = model_rows(&companion, &catalogue, &accounts, &Consent::default(), false, "", &[], "");
    assert!(notes[0].name.contains(&line) && !notes[0].name.contains("its own models"), "{}", notes[0].name);

    let input = Input { now: 1_000, on_gateway: false, builtin_runs_on: Some(line.clone()), ..Input::default() };
    let s = judge(&input);
    assert_eq!((s.state, s.words.as_str(), s.fix), ("set", "runs on 192.168.1.5:8080 · qwen3.8-flash", Fix::None));
    let s = judge(&Input { own_answered_at: Some(990), ..input.clone() });
    assert_eq!(s.words, format!("connected · {line}"));
    let unset = judge(&Input { builtin_runs_on: Some(String::new()), ..input });
    assert_eq!((unset.state, unset.fix), ("not-set-up", Fix::AddKey), "nothing set up is said, not dressed as a model");
    let nothing = MindSeen { builtin_runs_on: Some(String::new()), ..companion };
    assert_eq!(nothing.runs_on_words(), "nothing set up");
}

#[test]
fn switching_mind_never_relabels_what_an_earlier_mind_said() {
    use slint::Model as _;
    let transcript = slint::VecModel::<crate::MessageData>::default();
    let mind = crate::streaming::Speaker { mind: "Yantrik Mind".into(), model: "deepseek-v4.1-flash".into() };
    transcript.push(crate::streaming::reply_bubble(&mind));
    // `use_harness companion`: the next reply is the companion's, and only the next one.
    transcript.push(crate::streaming::reply_bubble(&crate::streaming::Speaker::companion()));
    let first = transcript.row_data(0).unwrap();
    assert_eq!((first.mind.as_str(), first.model.as_str()), ("Yantrik Mind", "deepseek-v4.1-flash"));
    assert_eq!(transcript.row_data(1).unwrap().mind, crate::wire::harness::BUILTIN_NAME);
    // The bubble names the message's own mind, and the one answering now only for a message
    // from before minds were kept on it.
    let bubble = include_str!("../../../yantrik-ui-slint/ui/components/chat_message.slint");
    assert!(bubble.contains("root.data.mind != \"\" ? root.data.mind : root.mind-name"), "the label is the message's own");
    let lens = include_str!("../../../yantrik-ui-slint/ui/components/intent_lens.slint");
    assert!(lens.contains("root.messages[idx - 1].mind != msg.mind"), "a new mind starts a new group");
}

#[test]
fn a_withdrawal_outranks_an_older_success() {
    let base = Input { now: 1_000, on_gateway: true, answer: Some(crate::answering::Answer { account_id: "free-groq".into(), account: "Groq".into(), model: "gpt-oss-20b".into(), lane: false, called_at: None, moved: None }), ..Input::default() };
    let fresh_call = Some(Call { account: "free-groq".into(), model: "gpt-oss-20b".into(), ..call(990, 200, "") });
    let ok_probe = Some(Probe { at: 990, outcome: Outcome::Ok });
    let connected = judge(&Input { last_call: fresh_call.clone(), probe: ok_probe.clone(), ..base.clone() });
    assert_eq!(connected.state, "connected", "before the tier is switched Off");
    let off = judge(&Input { last_call: fresh_call.clone(), probe: ok_probe.clone(), withdrawn: Some("tier_off"), ..base.clone() });
    assert_eq!((off.state, off.fix, off.words.as_str()), ("not-allowed", Fix::TurnOn, "switched off · turn it on in Free AI accounts"));
    let no_key = judge(&Input { last_call: fresh_call, probe: ok_probe, withdrawn: Some("key_missing"), ..base.clone() });
    assert_eq!((no_key.state, no_key.fix), ("key-missing", Fix::AddKey));
    let gone = judge(&Input { probe: Some(Probe { at: 990, outcome: Outcome::Gone }), ..base });
    assert_eq!((gone.state, gone.words.as_str()), ("not-set-up", "not set up · that model is gone"), "no endless checking");
}

#[test]
fn probes_of_accounts_that_left_the_list_are_forgotten() {
    super::probe_for_test("free-groq", Some(Outcome::Ok));
    super::probe_for_test("mine", Some(Outcome::Ok));
    super::keep_probes_of(&["mine".to_string()]);
    assert!(!super::probe_for_test("free-groq", None));
    assert!(super::probe_for_test("mine", None));
    super::keep_probes_of(&[]);
}

#[test]
fn a_withdrawn_tier_the_gateway_refused_is_never_connected_and_says_why() {
    // The real resolver gives no answer for a withdrawn tier (the gateway refuses it first), so
    // `judge` is handed only the refusal. A probe and a call that were fine must not matter.
    let said = |code: &'static str| {
        let refusal = yantrik_gateway::Refusal::new(403, code, "x");
        let i = Input { now: 1_000, on_gateway: true, answer: None, refusal: Some(refusal), last_call: Some(call(990, 200, "ok")), probe: Some(Probe { at: 990, outcome: Outcome::Ok }), ..Input::default() };
        judge(&i)
    };
    let off = said("tier_off");
    assert_eq!((off.state, off.words.as_str(), off.fix), ("not-allowed", "switched off \u{b7} turn it on in Free AI accounts", Fix::TurnOn));
    for code in ["key_missing", "vault_locked"] {
        let s = said(code);
        assert_eq!((s.state, s.words.as_str(), s.fix), ("key-missing", "key missing", Fix::AddKey), "{code}");
    }
    let s = said("keys_not_known_yet");
    assert_eq!((s.state, s.words.as_str(), s.fix), ("checking", "checking", Fix::None));
    for code in ["tier_off", "key_missing", "vault_locked", "keys_not_known_yet"] {
        let s = said(code);
        assert_ne!(s.state, "connected", "{code}");
        assert!(!s.words.contains("not set up"), "{code}: {}", s.words);
    }
}

#[test]
fn an_installed_stopped_mind_says_it_starts_when_chosen_and_is_selectable() {
    let mut m = mind("mind", false, true);
    m.attached = false;
    m.active = false;
    m.state = State::Ready.key().into();
    let rows = mind_rows(&[mind("hermes", false, true), m], |_| false);
    assert!(rows[0].current && rows[0].id == "hermes");
    assert_eq!(rows[1].words, "starts when you choose it");
    assert!(rows[1].selectable);
    assert!(super::picker_choice_goes_to_choose("mind", false, State::Ready.key()));
}

#[test]
fn minds_that_need_settings_do_not_offer_to_start() {
    for (id, state) in [
        ("mind", State::NotInstalled),
        ("mind", State::Installing),
        ("mind", State::NeedsSetup),
        ("hermes", State::Ready),
    ] {
        let m = MindSeen { attached: false, active: false, state: state.key().into(), ..mind(id, false, true) };
        let rows = mind_rows(&[m], |_| false);
        assert!(!rows[0].selectable && rows[0].words.contains("Settings"));
        assert!(!super::picker_choice_goes_to_choose(id, false, state.key()));
    }
}
