//! Claude through its own API (#2110): an account at `api.anthropic.com` is spoken to in the Messages API, so that its prompt
//! cache works. The minds still speak the OpenAI shape to the gateway; the translation lives behind [`crate::upstream::Upstream::chat`].
//!
//! One purpose a file: [`request`] (the body), [`content`] (messages), [`tools`], [`cache`] (cache points), [`effort`] (thinking),
//! [`kept`] (thinking blocks kept for a tool turn), [`answer`] (a JSON answer), [`stream`] (an event stream), [`fail`] (errors and
//! stop reasons), [`wire`] (the one place a key is used).

mod answer;
mod binding;
mod cache;
mod content;
mod effort;
mod fail;
mod ids;
mod kept;
mod mend;
mod request;
mod stream;
mod tools;
mod way;
mod wire;

#[cfg(test)]
mod log_catch;
#[cfg(test)]
mod replay;
#[cfg(test)]
pub(crate) mod stand_in;
#[cfg(test)]
mod strict;
#[cfg(test)]
mod tests_answer;
#[cfg(test)]
mod tests_body;
#[cfg(test)]
mod tests_errors;
#[cfg(test)]
mod tests_fallback;
#[cfg(test)]
mod tests_real_loop;
#[cfg(test)]
mod tests_request;
#[cfg(test)]
mod tests_round2;
#[cfg(test)]
mod tests_round3;
#[cfg(test)]
mod tests_round2_answers;
#[cfg(test)]
mod tests_route;
#[cfg(test)]
mod tests_silence;
#[cfg(test)]
mod tests_stream;
#[cfg(test)]
mod tests_turn;

use std::io::Read;

use serde_json::{json, Value};
use yantrik_ml::provider::pool::headers::observe;

pub(crate) use binding::shared_refused;
pub(crate) use kept::{shared, Kept};
pub use way::Way;
pub(crate) use way::old_way_for;
pub(crate) use stream::BEAT_GAP;
pub(crate) use wire::Ureq;

use crate::upstream::{Reply, Unreachable};

/// What a native send returns before it is made into a [`Reply`]: the status, the headers as the provider wrote them, the body.
pub(crate) struct Raw {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

/// The transport. The real one is [`Ureq`]; a test's stand-in server is another.
pub(crate) trait Wire: Send + Sync {
    fn post(&self, url: &str, headers: &[(&str, String)], body: &[u8]) -> Result<Raw, Unreachable>;
}

/// What a call needs besides its body.
pub(crate) struct Ctx<'a> {
    /// The switch back to `chat/completions` (off by default).
    pub old_way: bool,
    pub kept: &'a Kept,
    /// Whose thinking blocks are kept and read: the harness's own identity.
    pub grant: &'a str,
    /// What the account has refused of the thinking-binding controls.
    pub refused: &'a binding::Refused,
    /// How many kept thinking blocks the API left out of this call (`input_transformations`), for the call's log line.
    pub drops: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// The least time between two signs of life written into a stream while the answer is silent.
    pub beat: std::time::Duration,
}

/// The switch back: the account's entry says which way, and `YANTRIK_CLAUDE_OLD_WAY` (1 or 0) is above it.
pub(crate) fn old_way_set(entry: Way) -> bool {
    old_way_for(std::env::var("YANTRIK_CLAUDE_OLD_WAY").ok().as_deref(), entry)
}

/// Whether an account at `address` is spoken to natively: its parsed host is Anthropic's (the way
/// [`crate::own_search_models::kind_at`] parses it, no second parser), and the switch back is not set.
pub(crate) fn native_at(address: &str, old_way: bool) -> bool {
    !old_way && crate::own_search_models::kind_at(address) == Some(crate::own_search_models::Kind::Anthropic)
}

/// `scheme://host[:port]/v1/messages` from the account's address: the sign-in details, path, query and fragment of the address are not
/// carried over.
fn messages_url(address: &str) -> Option<String> {
    let u = url::Url::parse(address.trim()).ok()?;
    let host = u.host_str()?.trim_end_matches('.');
    let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{host}{port}/v1/messages", u.scheme()))
}

/// The ids of the calls the model made in this chat, which is what its kept thinking is held by.
fn call_ids(openai: &Value) -> Vec<String> {
    let all = openai["messages"].as_array().into_iter().flatten().flat_map(|m| m["tool_calls"].as_array().into_iter().flatten());
    all.filter_map(|c| c["id"].as_str().map(str::to_string)).collect()
}

fn header<'a>(raw: &'a Raw, name: &str) -> Option<&'a str> {
    raw.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn refused(status: u16, message: &str) -> Reply {
    let body = fail::error_body(status, b"");
    let body = serde_json::to_vec(&json!({ "error": { "message": message, "type": body["error"]["type"], "code": body["error"]["type"] } })).unwrap_or_default();
    Reply { status, content_type: "application/json".into(), retry_after: None, observed: Default::default(), body: Box::new(std::io::Cursor::new(body)) }
}

/// The call, when the account is spoken to natively; `None` when it is not (the caller sends it the old way).
pub(crate) fn chat(wire: &dyn Wire, ctx: &Ctx, base_url: &str, key: Option<&str>, body: &[u8]) -> Option<Result<Reply, Unreachable>> {
    if !native_at(base_url, ctx.old_way) {
        return None;
    }
    let url = messages_url(base_url)?;
    let Ok(openai) = serde_json::from_slice::<Value>(body) else {
        return Some(Ok(refused(400, "The request body must be JSON.")));
    };
    let model = openai["model"].as_str().unwrap_or_default();
    let account = binding::account(base_url, key, model);
    let mut plan = request::Plan { bind: !ctx.refused.has(account) };
    // An account that refuses the thinking-binding controls is sent the call once more without them (and without the kept blocks); a
    // lost block is no error the person sees.
    for second_try in [false, true] {
        let built = request::translate_with(&openai, ctx, plan);
        let mut headers = vec![("anthropic-version", wire::VERSION.to_string()), ("accept", "application/json, text/event-stream".to_string())];
        if built.bound {
            headers.push(("anthropic-beta", binding::BETA.to_string()));
        }
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            headers.push(("x-api-key", k.to_string()));
        }
        let payload = serde_json::to_vec(&built.body).unwrap_or_default();
        let raw = match wire.post(&url, &headers, &payload) {
            Ok(raw) => raw,
            Err(u) => return Some(Err(u)),
        };
        let model = built.body["model"].as_str().unwrap_or_default().to_string();
        let get = |name: &str| header(&raw, name).map(str::to_string);
        let observed = observe(get);
        let retry_after = matches!(raw.status, 429 | 503 | 529).then(|| crate::wait::named_wait(header(&raw, "retry-after"), header(&raw, "ratelimit-reset"))).flatten();
        let status = raw.status;
        let native_stream = header(&raw, "content-type").is_some_and(|c| c.contains("event-stream"));
        let reply = |content_type: &str, body: Box<dyn Read + Send>| Reply { status, content_type: content_type.into(), retry_after, observed: observed.clone(), body };
        if !(200..300).contains(&status) {
            let mut text = Vec::new();
            let _ = raw.body.take(1 << 20).read_to_end(&mut text);
            let words = serde_json::from_slice::<Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_default();
            // Kept thinking can be what the API refuses: the call goes once more without it (and without the controls), the person sees
            // no error. Only an account that does not know the controls is remembered, by model.
            let trouble = binding::trouble(&words).filter(|t| plan.bind && !second_try && (*t != binding::Trouble::Controls || built.bound));
            if let (400, Some(trouble)) = (status, trouble) {
                tracing::warn!(model = %model, why = trouble.word(), "thinking kept for this chat was left out and the call is sent again");
                if trouble == binding::Trouble::Controls {
                    ctx.refused.note(account);
                }
                if trouble == binding::Trouble::Signature {
                    // The next step of this chat would be refused the same way, and sent twice: forget what is kept for it.
                    ctx.kept.forget(ctx.grant, &call_ids(&openai));
                }
                plan = request::Plan { bind: false };
                continue;
            }
            let out = serde_json::to_vec(&fail::error_body(status, &text)).unwrap_or_default();
            return Some(Ok(reply("application/json", Box::new(std::io::Cursor::new(out)))));
        }
        if built.stream && native_stream {
            return Some(Ok(reply("text/event-stream", Box::new(stream::Chunks::new(raw.body, ctx, &model)))));
        }
        // A whole answer: read, translated, handed over whole.
        let mut text = Vec::new();
        let read = raw.body.take(64 << 20).read_to_end(&mut text);
        let out = match (read, serde_json::from_slice::<Value>(&text)) {
            (Ok(_), Ok(native)) => answer::completion(&native, ctx),
            _ => return Some(Err(Unreachable { code: "answer_cut", message: "Connection lost: the answer was cut off.".into() })),
        };
        return Some(Ok(reply("application/json", Box::new(std::io::Cursor::new(serde_json::to_vec(&out).unwrap_or_default())))));
    }
    None
}
