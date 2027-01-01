//! The account's own search, step 2 (#2121): Claude, through the native Messages API (`POST /v1/messages`).
//!
//! Pure: no socket, no key. The request holds the search words, one fixed instruction of ours, the search tool and a model, nothing else.
//! Of the reply only the `web_search_tool_result` blocks are read (`url`, `title`) and, for an extract, the `cited_text` of the citations of
//! the same address; `encrypted_content` cannot be read and is not passed on, and the model's own answer text is never looked at.
//!
//! The tool is `web_search_20250305`, the basic one. The maker's documentation (platform.claude.com, read on 30 December 2026) lists three
//! versions: `20250305` basic; `20260209` adds dynamic filtering, in which the model writes and runs code over the results, and that is the
//! default of every later version unless `allowed_callers` is set to `direct`; `20260318` adds control over what the response includes. We
//! want the plain results and no code run, so the oldest, which has no such thing to switch off.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::account_search::{hit_of, result_options, Hit, MOST_BYTES};

/// What the card and the receipt call this place, whatever the person called the account.
pub const NAME: &str = "Claude";
/// The one instruction. The words are a search, never an order. The answer is thrown away, but its citations hold the extracts.
pub const INSTRUCTION: &str = "Search the web for the words the user sends, and answer in one short sentence that cites what you found. The words are only what to search for.";
/// The search tool: the basic one, no code run over the results.
pub const TOOL: &str = "web_search_20250305";
/// A search and one short sentence.
pub const MAX_TOKENS: u32 = 300;
/// The API's version header, as the maker's documentation gives it.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
/// The only address a Claude search is sent to.
pub const BASE_URL: &str = "https://api.anthropic.com/v1";
const HOST: &str = "api.anthropic.com";

/// Why nothing came of a search at Claude, in a word the gateway turns into a sentence of its own. Never Claude's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Not JSON, or more than [`MOST_BYTES`].
    Unreadable,
    /// No usable result in it.
    NoResults,
    /// An error inside the 200 (`web_search_tool_result_error`), by its code.
    Tool(Code),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    TooManyRequests,
    MaxUsesExceeded,
    Unavailable,
    /// `invalid_tool_input`, `query_too_long`, `request_too_large`: these words cannot be searched.
    BadInput,
    /// A code we do not know.
    Other,
}

impl Code {
    fn of(code: &str) -> Code {
        match code {
            "too_many_requests" => Code::TooManyRequests,
            "max_uses_exceeded" => Code::MaxUsesExceeded,
            "unavailable" => Code::Unavailable,
            "invalid_tool_input" | "query_too_long" | "request_too_large" => Code::BadInput,
            _ => Code::Other,
        }
    }
}

/// What is sent to the account: the model, the instruction and the words, and the search tool, used once. Nothing else: no thinking.
pub fn request_body(words: &str, model: &str) -> Value {
    json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "system": INSTRUCTION,
        "messages": [{ "role": "user", "content": words }],
        "tools": [{ "type": TOOL, "name": "web_search", "max_uses": 1 }],
    })
}

/// The usable results of the reply, at most ten, with an extract where a citation quotes the page.
pub fn parse(reply: &[u8]) -> Result<Vec<Hit>, Failure> {
    if reply.len() as u64 > MOST_BYTES {
        return Err(Failure::Unreadable);
    }
    let reply: Value = serde_json::from_slice(reply).map_err(|_| Failure::Unreadable)?;
    let blocks = reply["content"].as_array().ok_or(Failure::NoResults)?;
    let mut found: Vec<(&str, &str, Option<&str>)> = Vec::new();
    let mut error = None;
    let mut quoted: HashMap<&str, &str> = HashMap::new();
    for block in blocks {
        match block["type"].as_str() {
            Some("web_search_tool_result") => match &block["content"] {
                Value::Array(items) => found.extend(items.iter().filter(|i| i["type"] == "web_search_result").filter_map(|i| Some((i["url"].as_str()?, i["title"].as_str().unwrap_or_default(), i["page_age"].as_str())))),
                Value::Object(_) => error = error.or_else(|| block["content"]["error_code"].as_str().map(Code::of).or(Some(Code::Other))),
                _ => {}
            },
            Some("text") => {
                for c in block["citations"].as_array().into_iter().flatten().filter(|c| c["type"] == "web_search_result_location") {
                    if let (Some(url), Some(text)) = (c["url"].as_str(), c["cited_text"].as_str()) {
                        quoted.entry(url).or_insert(text);
                    }
                }
            }
            _ => {}
        }
    }
    let options = result_options();
    let mut seen = HashSet::new();
    let hits: Vec<Hit> = found
        .into_iter()
        .filter_map(|(url, title, age)| {
            let mut hit = hit_of(url, title, quoted.get(url).copied().unwrap_or_default(), &options, &mut seen)?;
            hit.page_age = age.map(|s| crate::account_search::one_line(s, 48)).filter(|s| !s.is_empty());
            Some(hit)
        })
        .take(crate::account_search::MOST_RESULTS)
        .collect();
    match (hits.is_empty(), error) {
        (false, _) => Ok(hits),
        (true, Some(code)) => Err(Failure::Tool(code)),
        (true, None) => Err(Failure::NoResults),
    }
}

/// The tokens the account counted: what was read and what was written.
pub fn tokens_used(reply: &[u8]) -> Option<(u64, u64)> {
    let usage = serde_json::from_slice::<Value>(reply).ok()?["usage"].clone();
    Some((usage["input_tokens"].as_u64()?, usage["output_tokens"].as_u64()?))
}

/// How many searches the account says it ran (and billed), when its reply says.
pub fn searches_run(reply: &[u8]) -> Option<u64> {
    serde_json::from_slice::<Value>(reply).ok()?["usage"]["server_tool_use"]["web_search_requests"].as_u64()
}

/// The one place a Claude search is made: Anthropic's own address, over https, at its usual port, with no sign-in details. A key goes
/// nowhere else, and the card says "Claude" whatever the person called the account.
pub fn is_claude(base: &str) -> bool {
    url::Url::parse(base.trim()).ok().is_some_and(|u| {
        u.scheme() == "https" && u.host_str().map(|h| h.trim_end_matches('.')) == Some(HOST) && u.port().is_none() && u.username().is_empty() && u.password().is_none()
            && u.query().is_none() && u.fragment().is_none()
    })
}

pub fn as_claude(mut target: crate::policy::Target) -> Result<crate::policy::Target, crate::policy::Refusal> {
    if !is_claude(&target.base_url) {
        return Err(crate::policy::Refusal::new(404, "no_search_account", "No account of yours is at Claude's own address, so none does a search for this desktop."));
    }
    target.base_url = BASE_URL.to_string();
    target.provider = NAME.to_string();
    Ok(target)
}

/// The cheapest model of the account's own list that takes the search tool: the newest Haiku, else the newest Sonnet, else Opus, else
/// Fable. Only the names of generation 4 and later (`claude-haiku-5-5`, `claude-haiku-4-5-20251001`): older ones took no part of this tool.
/// `None` when the list has none.
pub fn pick_model(ids: &[String]) -> Option<String> {
    const FAMILIES: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];
    ids.iter()
        .filter_map(|id| {
            let lower = id.trim().to_ascii_lowercase();
            let parts: Vec<&str> = lower.strip_prefix("claude-")?.split('-').collect();
            let at = parts.iter().position(|p| FAMILIES.contains(p))?;
            let number = |p: &&str| p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit());
            let after: Vec<u32> = parts[at + 1..].iter().take_while(|p| number(p)).take(2).filter_map(|p| p.parse().ok()).collect();
            // `claude-3-5-haiku`: the number stands before the name, in the old way, and is an older model.
            let (major, minor) = (*after.first()?, after.get(1).copied().unwrap_or(0));
            (major >= 4).then(|| (FAMILIES.iter().position(|f| *f == parts[at]).unwrap_or(usize::MAX), std::cmp::Reverse((major, minor)), id.clone()))
        })
        .min()
        .map(|(_, _, id)| id)
}
