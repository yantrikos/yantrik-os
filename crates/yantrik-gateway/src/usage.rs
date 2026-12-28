//! The token usage an upstream answer reports.

use serde_json::Value;

/// The last `usage` an answer reports, (prompt, completion): a JSON body, or the data lines of a stream.
pub fn usage(bytes: &[u8]) -> Option<(u64, u64)> {
    last(bytes, |u| Some((u.get("prompt_tokens")?.as_u64().unwrap_or(0), u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0))))
}

/// How many of the prompt's tokens it says came from the provider's cache; 0 when it does not say.
pub(crate) fn cached(bytes: &[u8]) -> u64 {
    last(bytes, |u| u.pointer("/prompt_tokens_details/cached_tokens")?.as_u64()).unwrap_or(0)
}

fn last<T>(bytes: &[u8], of: impl Fn(&Value) -> Option<T>) -> Option<T> {
    let text = String::from_utf8_lossy(bytes);
    let read = |v: &Value| of(v.get("usage")?);
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        return read(&v);
    }
    text.lines()
        .rev()
        .filter_map(|l| l.trim().strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find_map(|v| read(&v))
}
