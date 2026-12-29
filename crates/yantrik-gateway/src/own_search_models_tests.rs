//! Which models search by themselves, and which account is which (#2121, round 4): the kind of an account is known by its parsed host, the
//! hosts are the ones our catalogue ships, and the list per account is exact and without regard to case.

use yantrik_ml::provider::KNOWN_PROVIDERS;

use crate::own_search_models::{kind_at, searches_alone_at};

/// The providers for which we have a list.
const WITH_A_LIST: [&str; 5] = ["groq", "openrouter", "nanogpt", "perplexity", "openai"];

#[test]
fn every_provider_with_a_list_is_recognised_at_the_address_our_catalogue_ships() {
    for id in WITH_A_LIST {
        let shipped = KNOWN_PROVIDERS.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{id} is not in the catalogue")).default_base_url;
        assert!(kind_at(shipped).is_some(), "{id} at {shipped} is not recognised");
    }
}

#[test]
fn an_account_is_known_by_its_parsed_host_however_it_is_written() {
    for address in [
        "https://api.groq.com/openai/v1", "HTTPS://API.GROQ.COM/openai/v1", "https://api.groq.com./openai/v1", "https://api.groq.com:8443/openai/v1",
        "https://x@api.groq.com/openai/v1", "https://user:pw@API.Groq.com.:443/openai/v1", "  https://api.groq.com/openai/v1 ", "https://api.groq.com",
    ] {
        assert!(kind_at(address).is_some(), "{address}");
        assert_eq!(kind_at(address), kind_at("https://api.groq.com/openai/v1"), "{address}");
        assert!(searches_alone_at(address, "compound-beta"), "{address}");
    }
    for other in ["https://api.groq.com.evil.example/v1", "https://evil.example/api.groq.com", "https://notapi.groq.com/v1", "https://evil.example/@api.groq.com", "http://127.0.0.1:11434/v1", "not an address", ""] {
        assert!(kind_at(other).is_none(), "{other}");
        assert!(!searches_alone_at(other, "compound-beta") && !searches_alone_at(other, "x:online") && !searches_alone_at(other, "sonar"), "{other}");
    }
}

/// (address, model) pairs that search by themselves, and some that do not.
const YES: [(&str, &str); 46] = [
    ("https://openrouter.ai/api/v1", "openai/o3-deep-research:nitro"), ("https://openrouter.ai/api/v1", "openai/gpt-5-search-api:free"),
    ("https://openrouter.ai/api/v1", "openai/o3-deep-research-2025-06-26:free"), ("https://openrouter.ai/api/v1", "@preset/web"), ("https://openrouter.ai/api/v1", "openai/gpt-4o@preset/web"),
    ("https://api.nano-gpt.com/v1", "perplexity/sonar"), ("https://api.nano-gpt.com/v1", "hyperresearch/ousia-1"), ("https://api.nano-gpt.com/v1", "gpt-4o-search-preview"),
    ("https://api.nano-gpt.com/v1", "openai/o3-deep-research:reasoning-exclude"), ("https://api.nano-gpt.com/v1", "openai/gpt-6.1-sol:redaction:online"),
    ("https://api.nano-gpt.com/v1", "gpt-5:online"), ("https://api.nano-gpt.com/v1", "GPT-5:ONLINE"), ("https://api.nano-gpt.com/v1", "claude-x:online/linkup-deep"),
    ("https://api.nano-gpt.com/v1", "x:online/exa-fast"), ("https://api.nano-gpt.com/v1", "x:thinking:online"), ("https://nano-gpt.com/api/v1", "x:online/linkup"),
    ("https://api.nano-gpt.com/v1", "sonar"), ("https://api.nano-gpt.com/v1", "sonar-pro"), ("https://api.nano-gpt.com/v1", "Sonar-Deep-Research"),
    ("https://openrouter.ai/api/v1", "openai/gpt-oss-120b:online"), ("https://openrouter.ai/api/v1", "x:online/exa"), ("https://openrouter.ai/api/v1", "perplexity/sonar"),
    ("https://openrouter.ai/api/v1", "Perplexity/Sonar-Pro"), ("https://openrouter.ai/api/v1", "perplexity/anything"),
    ("https://openrouter.ai/api/v1", "openai/gpt-4o-search-preview"), ("https://openrouter.ai/api/v1", "openai/gpt-4o-mini-search-preview"),
    ("https://openrouter.ai/api/v1", "openai/gpt-5-search-api"), ("https://openrouter.ai/api/v1", "openai/o3-deep-research"), ("https://openrouter.ai/api/v1", "openai/o4-mini-deep-research"),
    ("https://openrouter.ai/api/v1", "openai/o3-deep-research-2025-06-26"),
    ("https://api.openai.com/v1", "gpt-4o-search-preview"), ("https://api.openai.com/v1", "gpt-4o-search-preview-2025-03-11"), ("https://api.openai.com/v1", "gpt-4o-mini-search-preview"),
    ("https://api.openai.com/v1", "gpt-4o-mini-search-preview-2025-03-11"), ("https://api.openai.com/v1", "gpt-5-search-api"), ("https://api.openai.com/v1", "gpt-5-search-api-2025-10-14"),
    ("https://api.openai.com/v1", "o3-deep-research"), ("https://api.openai.com/v1", "o3-deep-research-2025-06-26"), ("https://api.openai.com/v1", "o4-mini-deep-research"),
    ("https://api.openai.com/v1", "O4-Mini-Deep-Research-2025-06-26"),
    ("https://api.groq.com/openai/v1", "compound"), ("https://api.groq.com/openai/v1", "compound-mini"), ("https://api.groq.com/openai/v1", "groq/compound-beta"),
    ("https://api.groq.com/openai/v1", "COMPOUND-BETA"), ("https://api.perplexity.ai", "sonar"), ("https://api.perplexity.ai", "whatever-it-is-called"),
];

const NO: [(&str, &str); 24] = [
    ("https://api.nano-gpt.com/v1", "gpt-5"), ("https://api.nano-gpt.com/v1", "x:online-not"), ("https://api.nano-gpt.com/v1", "online:x"), ("https://api.nano-gpt.com/v1", "x:thinking"),
    ("https://api.nano-gpt.com/v1", "x:onlinefoo"), ("https://api.nano-gpt.com/v1", "perplexity/hydra-1-flash"), ("https://api.nano-gpt.com/v1", "deep-research-lite"),
    ("https://openrouter.ai/api/v1", "openai/gpt-oss-120b"), ("https://openrouter.ai/api/v1", "x:search"), ("https://openrouter.ai/api/v1", "sonar"),
    ("https://openrouter.ai/api/v1", "anthropic/perplexity/x"), ("https://openrouter.ai/api/v1", "openai/gpt-4o"), ("https://openrouter.ai/api/v1", "openai/gpt-4o-search-previewer"),
    ("https://openrouter.ai/api/v1", "other/o3-deep-research"),
    ("https://api.openai.com/v1", "gpt-4o"), ("https://api.openai.com/v1", "gpt-5"), ("https://api.openai.com/v1", "o3"), ("https://api.openai.com/v1", "gpt-4o-search-preview-latest"),
    ("https://api.openai.com/v1", "gpt-4o-search-preview-2025-3-11"), ("https://api.openai.com/v1", "my-deep-research"),
    ("https://api.groq.com/openai/v1", "gpt-oss-120b"), ("https://api.groq.com/openai/v1", "xcompound"),
    ("http://127.0.0.1:11434/v1", "x:online"), ("http://localhost:11434/v1", "compound-beta"),
];

#[test]
fn the_exact_list_per_account_matches_on_the_resolved_target_without_regard_to_case() {
    for (address, model) in YES {
        assert!(searches_alone_at(address, model), "{model} at {address} searches by itself");
    }
    for (address, model) in NO {
        assert!(!searches_alone_at(address, model), "{model} at {address} does not");
    }
}
