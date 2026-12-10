//! The token usage an upstream answer reports.

use serde_json::Value;

/// The last `usage` an answer reports: a JSON body, or the data lines of a stream.
pub fn usage(bytes: &[u8]) -> Option<(u64, u64)> {
    let text = String::from_utf8_lossy(bytes);
    let read = |v: &Value| {
        let u = v.get("usage")?;
        Some((u.get("prompt_tokens")?.as_u64().unwrap_or(0), u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0)))
    };
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        return read(&v);
    }
    text.lines()
        .rev()
        .filter_map(|l| l.trim().strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find_map(|v| read(&v))
}
