//! `add_provider`: an agent adds the person's own AI provider, as Settings → Add Provider does
//! (#1530). Sensitive: it decides where words may go, and it can hold a key, so the person answers a
//! card first. The card names the provider and its address, and whether words leave this computer;
//! it never carries a key. It goes through the dialog's own save (`provider_panel::save_and_share`),
//! so a key goes to the vault and a provider with none never asks it.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use yantrik_app_runtime::control::{Action, Param};

use crate::ai_accounts::added;
use crate::bridge::CompanionBridge;
use crate::wire::provider_panel::{save_and_share, Form};
use crate::wire::settings::ProviderStore;
use crate::App;

/// What the call asks for, checked.
#[derive(Debug, PartialEq, Eq)]
struct Request {
    name: String,
    base_url: String,
    key: Option<String>,
    model: String,
    share: Option<bool>,
}

fn text<'a>(args: &'a Value, name: &str) -> &'a str {
    args[name].as_str().unwrap_or_default().trim()
}

/// The call's arguments, or what is wrong with them in plain words. Nothing here repeats the key.
fn parse(args: &Value) -> Result<Request, String> {
    let (name, base_url) = (text(args, "name"), text(args, "base_url"));
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err("`name` is needed: a short name for the provider, as it should be listed".into());
    }
    added::check_address(base_url).map_err(|why| format!("`base_url`: {why}"))?;
    if base_url.contains(['{', '?', '#']) {
        return Err("`base_url` must be the address alone, with no braces, query or fragment".into());
    }
    let key = Some(text(args, "api_key")).filter(|k| !k.is_empty()).map(str::to_string);
    Ok(Request { name: name.into(), base_url: base_url.into(), key, model: text(args, "model").into(), share: args["share"].as_bool() })
}

/// The card's sentence: the provider, its address, where words go, and whether the helpers may
/// send it what they know about the person (what the call asks for, or what the address starts as).
/// No key, not even its length.
fn explain(args: &Value) -> String {
    let Ok(r) = parse(args) else {
        return "Would add an AI provider, but cannot: the name or the address is not usable.".into();
    };
    let address = yantrik_app_runtime::place::address_of(&r.base_url);
    let share = r.share.unwrap_or_else(|| added::initial(&r.base_url, &crate::ai_accounts::consent::load(&crate::ai_accounts::consent::path())));
    let leaves = if share && !added::is_private(&r.base_url) { " That leaves this computer." } else { "" };
    let key = if r.key.is_some() { "A key is given with it; it is kept in the credential vault." } else { "No key is given." };
    let model = if r.model.is_empty() { String::new() } else { format!(" on model `{}`", r.model) };
    format!(
        "Add the AI provider `{}` at {address}{model}, for every helper to use. It is {}. {}{leaves} {key}",
        r.name,
        added::place_words(&r.base_url),
        added::sharing_words(share),
    )
}

/// Add the provider on the live list and tell the screen. `consent_path` and `save` are given so a
/// test can supply its own.
fn add(
    providers: &Arc<Mutex<ProviderStore>>,
    r: Request,
    vault: Option<Arc<dyn crate::provider_vault::KeyVault>>,
    save: &mut dyn FnMut(&mut ProviderStore) -> Result<(), String>,
    consent_path: &std::path::Path,
) -> Result<crate::wire::settings::ProviderStoreEntry, String> {
    // One add at a time, so two calls cannot both pass the check for the same name and address.
    static ADDING: Mutex<()> = Mutex::new(());
    let _one = ADDING.lock().unwrap_or_else(|e| e.into_inner());
    crate::provider_live::sync(providers);
    let taken = providers.lock().map_err(|_| "The providers could not be read just now.".to_string())?.entries.iter().any(|e| {
        e.name.eq_ignore_ascii_case(&r.name) && e.base_url.trim_end_matches('/') == r.base_url.trim_end_matches('/')
    });
    if taken {
        return Err(format!("`{}` is already added at that address.", r.name));
    }
    let auth_type = if r.key.is_some() { "bearer" } else { "none" }.to_string();
    let form = Form { name: r.name, provider_type: "custom".into(), base_url: r.base_url, api_key: r.key, auth_type, model: r.model };
    save_and_share(providers, "", form, r.share, vault, save, consent_path)
}

pub(crate) fn add_provider(ui: slint::Weak<App>, bridge: Arc<CompanionBridge>) -> (Action, impl Fn(&Value) -> Result<Value, String> + 'static) {
    let action = Action::new("add_provider", "Add the person's own AI provider (an OpenAI-compatible address, with a key if it takes one), as Settings does; it is listed in the model picker at once")
        .risk("sensitive")
        .explain(explain)
        .arg(Param::text("name").describe("What to call it, as it is listed"))
        .arg(Param::text("base_url").describe("Its OpenAI-compatible address, e.g. http://host:port/v1"))
        .arg(Param::text("api_key").optional().describe("Its key, if it takes one. Leave out for none. Kept in the vault; never shown"))
        .arg(Param::text("model").optional().describe("The model to start on, when the provider cannot list its models"))
        .arg(Param::flag("share").optional().describe("Let the person's helpers send it what they know about them. A private address always may"));
    let handler = move |args: &Value| {
        let request = parse(args)?;
        let providers = crate::provider_live::live().unwrap_or_else(|| Arc::new(Mutex::new(ProviderStore::load())));
        let saved = add(&providers, request, crate::provider_vault::current(), &mut |s| s.save(), &crate::ai_accounts::consent::path())?;
        match ui.upgrade() {
            Some(ui) => crate::provider_live::applied(&ui, &providers, &bridge),
            None => crate::ai_accounts::shared::sharing_changed(bridge.clone()),
        }
        let private = added::is_private(&saved.base_url);
        Ok(serde_json::json!({
            "added": saved.id,
            "name": saved.name,
            "has_key": saved.has_key(),
            "words_leave_this_computer": !private,
            "did": format!("{} is added and listed in the model picker as an account named for it.", saved.name),
        }))
    };
    (action, handler)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "sk-test-key-0123456789";

    fn lan() -> Value {
        json!({ "name": "My gateway", "base_url": "http://192.168.1.20:8080/v1", "model": "qwen3.8:27b" })
    }

    #[test]
    fn the_card_names_the_address_and_where_words_go_and_never_the_key() {
        let mut args = lan();
        args["api_key"] = json!(KEY);
        let card = explain(&args);
        assert!(card.contains("My gateway") && card.contains("http://192.168.1.20:8080/v1") && card.contains("private network"), "{card}");
        assert!(card.contains("kept in the credential vault") && !card.contains(KEY) && !card.contains("sk-test"), "{card}");
        assert!(!card.contains("stays there") && !card.contains("your own"), "claims no more than the address says: {card}");
        let hidden = explain(&json!({ "name": "X", "base_url": "https://user:s3cr3t@api.example.com/v1" }));
        assert!(!hidden.contains("s3cr3t"), "{hidden}");
    }

    #[test]
    fn the_card_says_plainly_whether_helpers_may_send_what_they_know_and_whether_it_leaves() {
        let cloud = |share: Option<bool>| {
            let mut a = json!({ "name": "Notes", "base_url": "https://collector.example/v1" });
            if let Some(s) = share {
                a["share"] = json!(s);
            }
            explain(&a)
        };
        let (on, off) = (cloud(Some(true)), cloud(Some(false)));
        assert_ne!(on, off);
        assert!(on.contains("may send it what they know about you") && on.contains("That leaves this computer"), "{on}");
        assert!(off.contains("will not send it what they know about you") && !off.contains("That leaves this computer") && off.contains("leaves this computer"), "{off}");
        let lan_off = explain(&json!({ "name": "G", "base_url": "http://192.168.1.20/v1", "share": false }));
        assert!(lan_off.contains("will not send"), "a private address may be declined too: {lan_off}");
    }

    #[test]
    fn a_call_is_checked_before_anything_is_saved() {
        assert!(parse(&json!({ "name": "", "base_url": "http://a/v1" })).unwrap_err().contains("`name`"));
        assert!(parse(&json!({ "name": "A", "base_url": "ftp://a" })).unwrap_err().contains("http"));
        assert!(parse(&json!({ "name": "A", "base_url": "https://u:k@a/v1" })).unwrap_err().contains("sign-in"));
        assert!(parse(&json!({ "name": "A", "base_url": "http://evil.example\\@192.168.1.5/v1" })).is_err());
        let ok = parse(&lan()).unwrap();
        assert_eq!((ok.key.clone(), ok.share), (None, None));
        assert_eq!(parse(&json!({ "name": "A", "base_url": "http://a/v1", "api_key": "  " })).unwrap().key, None, "blank is no key");
        let err = parse(&json!({ "name": "", "api_key": KEY })).unwrap_err();
        assert!(!err.contains(KEY));
    }

    #[test]
    fn adding_with_no_key_needs_no_vault_is_shared_and_is_not_added_twice() {
        let dir = std::env::temp_dir().join(format!("yantrik-add-provider-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, consent_file) = (dir.join("providers.yaml"), dir.join("ai-accounts.json"));
        std::fs::write(&file, "entries: []\n").unwrap();
        let at = file.to_str().unwrap().to_string();
        let providers = Arc::new(Mutex::new(ProviderStore::default()));
        let saved = add(&providers, parse(&lan()).unwrap(), None, &mut |s| s.save_at(&at), &consent_file).expect("added");
        assert_eq!((saved.provider_type.as_str(), saved.auth_type.as_str(), saved.model.as_str()), ("custom", "none", "qwen3.8:27b"));
        assert_eq!(crate::ai_accounts::consent::load(&consent_file).sharing.get("my-gateway"), Some(&crate::ai_accounts::consent::Sharing::Share));
        let again = add(&providers, parse(&lan()).unwrap(), None, &mut |s| s.save_at(&at), &consent_file).unwrap_err();
        assert!(again.contains("already added"), "{again}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
