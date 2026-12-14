//! Which provider an account may wear the logo of (#1745, round 3).
//!
//! An account's `provider_type` is the catalogue preset the person chose, but its `base_url` can
//! be edited afterwards, and first run can add a "nearby" server on the LAN. So the preset's mark,
//! and its standing as a vendor or router for model marks (`yantrik_ui_kit::brand::mark_for_model`),
//! hold only while the base URL's host is the preset's own default host, over the same scheme.
//! For the local runners (`ollama`, `lmstudio`) that means a loopback host only: a server on
//! `192.168.x.x` is somebody's machine, not the person's Ollama. Anything else is `custom` for
//! marks, which has none.

use yantrik_ml::provider::ProviderDescriptor;

use crate::runs_on::identity::shown_host;

/// The provider type an account's marks go by: its `provider_type` while its `base_url` is the
/// preset's own, else `"custom"`. Never read from the account's display name or from anything the
/// endpoint returns.
pub fn provider_for_marks(provider_type: &str, base_url: &str) -> String {
    match ProviderDescriptor::by_id(provider_type) {
        Some(d) if is_the_presets_own(d, base_url) => provider_type.to_string(),
        _ => "custom".to_string(),
    }
}

/// The brand of a model's mark on an account: its family, under `mark_for_model`'s rule, judged
/// by the provider the account may claim.
pub fn model_brand(provider_type: &str, base_url: &str, model: &str) -> String {
    let provider = provider_for_marks(provider_type, base_url);
    yantrik_ui_kit::brand::id_of(yantrik_ui_kit::brand::mark_for_model(model, &provider)).to_string()
}

fn name_of(url: &str) -> String {
    let h = shown_host(url).to_ascii_lowercase();
    if let Some(inside) = h.strip_prefix('[') {
        return inside.split(']').next().unwrap_or("").to_string();
    }
    let without_port = match h.rsplit_once(':') {
        Some((n, port)) if !n.contains(':') && port.chars().all(|c| c.is_ascii_digit()) => Some(n.to_string()),
        _ => None,
    };
    without_port.unwrap_or(h)
}

fn scheme_of(url: &str) -> &str {
    url.split_once("://").map_or("", |(s, _)| s)
}

fn is_loopback(name: &str) -> bool {
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_the_presets_own(d: &ProviderDescriptor, base_url: &str) -> bool {
    let host = name_of(base_url);
    if host.is_empty() {
        return false;
    }
    if matches!(d.id, "ollama" | "lmstudio") {
        return is_loopback(&host);
    }
    scheme_of(base_url).eq_ignore_ascii_case(scheme_of(d.default_base_url)) && host == name_of(d.default_base_url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_keeps_its_mark_only_on_its_own_host() {
        assert_eq!(provider_for_marks("openrouter", "https://openrouter.ai/api/v1"), "openrouter");
        assert_eq!(provider_for_marks("anthropic", "https://api.anthropic.com/v1"), "anthropic");
        assert_eq!(provider_for_marks("cloudflare", "https://api.cloudflare.com/client/v4/accounts/abc/ai/v1"), "cloudflare");
        // An edited URL: an openrouter entry pointing elsewhere is custom, and so are its models.
        assert_eq!(provider_for_marks("openrouter", "https://evil.example/v1"), "custom");
        assert_eq!(provider_for_marks("openrouter", "https://openrouter.ai.evil.example/v1"), "custom");
        assert_eq!(provider_for_marks("openrouter", "http://openrouter.ai/api/v1"), "custom", "not over the preset's own scheme");
        assert_eq!(provider_for_marks("openrouter", "https://openrouter.ai@evil.example/v1"), "custom");
        assert_eq!(provider_for_marks("openrouter", ""), "custom");
        assert_eq!(model_brand("openrouter", "https://evil.example/v1", "x/claude-sonnet-4"), "");
        assert_eq!(model_brand("openrouter", "https://openrouter.ai/api/v1", "x/claude-sonnet-4"), "claude");
        assert_eq!(model_brand("anthropic", "https://api.anthropic.com/v1", "claude-sonnet-4"), "claude");
        assert_eq!(model_brand("anthropic", "https://api.anthropic.example/v1", "claude-sonnet-4"), "");
    }

    #[test]
    fn the_local_runners_count_on_loopback_only() {
        assert_eq!(provider_for_marks("ollama", "http://127.0.0.1:11434/v1"), "ollama");
        assert_eq!(provider_for_marks("ollama", "http://localhost:11434/v1"), "ollama");
        assert_eq!(provider_for_marks("ollama", "http://[::1]:11434/v1"), "ollama");
        assert_eq!(provider_for_marks("ollama", "http://192.168.1.20:11434/v1"), "custom", "a first-run nearby server on the LAN");
        assert_eq!(provider_for_marks("ollama", "http://10.0.0.2:11434/v1"), "custom");
        assert_eq!(provider_for_marks("lmstudio", "http://192.168.1.20:1234/v1"), "custom");
        assert_eq!(provider_for_marks("lmstudio", "http://localhost:1234/v1"), "lmstudio");
        assert_eq!(model_brand("ollama", "http://192.168.1.20:11434/v1", "llama3.3"), "");
        assert_eq!(model_brand("ollama", "http://127.0.0.1:11434/v1", "llama3.3"), "meta");
    }

    #[test]
    fn an_unknown_or_custom_provider_type_has_no_marks() {
        assert_eq!(provider_for_marks("custom", "https://api.anthropic.com/v1"), "custom");
        assert_eq!(provider_for_marks("", "https://api.anthropic.com/v1"), "custom");
        assert_eq!(model_brand("custom", "https://api.anthropic.com/v1", "claude-x"), "");
    }
}
