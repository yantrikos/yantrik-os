//! Which models search the web by themselves (#2121): an exact list per kind of account, decided on the resolved target (the account's
//! address and the model), without regard to case. A name is never guessed. A model at home is on no list.
//!
//! The kind of an account is its parsed host: `HTTPS://`, capitals, a dot after the host, a port and `x@` before the host are all that host.
//! The hosts are those our catalogue ships (`yantrik_ml::provider::KNOWN_PROVIDERS`: Groq, OpenRouter, NanoGPT, Perplexity, OpenAI), and
//! `own_search_models_tests` goes over the catalogue to see that each is known at its shipped address.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Groq,
    OpenRouter,
    NanoGpt,
    Perplexity,
    OpenAi,
}

/// Hosts by kind. NanoGPT also answers at `nano-gpt.com/api/v1` (its documentation's address), which our catalogue does not ship.
const HOSTS: [(&str, Kind); 6] = [
    ("api.groq.com", Kind::Groq),
    ("openrouter.ai", Kind::OpenRouter),
    ("api.nano-gpt.com", Kind::NanoGpt),
    ("nano-gpt.com", Kind::NanoGpt),
    ("api.perplexity.ai", Kind::Perplexity),
    ("api.openai.com", Kind::OpenAi),
];

/// OpenAI's models that search: search-preview, search-api and deep-research. Each as the bare name or with a snapshot date (`-YYYY-MM-DD`).
const OPENAI: [&str; 5] = ["gpt-4o-search-preview", "gpt-4o-mini-search-preview", "gpt-5-search-api", "o3-deep-research", "o4-mini-deep-research"];

/// The kind of account at `address`, by its parsed host.
pub(crate) fn kind_at(address: &str) -> Option<Kind> {
    let parsed = url::Url::parse(address.trim()).ok()?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    HOSTS.iter().find(|(h, _)| *h == host).map(|(_, kind)| *kind)
}

/// `…:online` or `…:online/<engine>` as a part after the first colon (`x:thinking:online` too).
fn online(model: &str) -> bool {
    model.split(':').skip(1).any(|part| part == "online" || part.starts_with("online/"))
}

/// `name` exactly, or `name-YYYY-MM-DD`.
fn named(model: &str, name: &str) -> bool {
    model.strip_prefix(name).is_some_and(|rest| {
        rest.is_empty() || rest.strip_prefix('-').is_some_and(|d| d.len() == 10 && d.bytes().enumerate().all(|(i, b)| if matches!(i, 4 | 7) { b == b'-' } else { b.is_ascii_digit() }))
    })
}

fn openai(model: &str) -> bool {
    OPENAI.iter().any(|name| named(model, name))
}

/// Whether the model at this address searches the web by itself.
pub fn searches_alone_at(address: &str, model: &str) -> bool {
    let Some(kind) = kind_at(address) else { return false };
    let model = model.trim().to_ascii_lowercase();
    match kind {
        // Groq's compound systems search and run code on their own.
        Kind::Groq => model.strip_prefix("groq/").unwrap_or(&model).starts_with("compound"),
        Kind::OpenRouter => online(&model) || model.starts_with("perplexity/") || model.strip_prefix("openai/").is_some_and(openai),
        Kind::NanoGpt => online(&model) || model.starts_with("sonar"),
        Kind::OpenAi => openai(&model),
        // Every Perplexity model answers from a search.
        Kind::Perplexity => true,
    }
}
