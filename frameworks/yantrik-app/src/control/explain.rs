//! `app.explain {action, args}`: the sentence about ONE call, in the app's own words (#137).
//! Moved out of `control.rs` unchanged (S7), which only shrinks.

use serde_json::Value;
use yantrik_ipc_contracts::email::ServiceError;
use yantrik_surface::{refusal, Caller};

use super::{on_ui_thread, unanswered};

/// The shell asks this when it builds an approval card for an action whose describe said
/// `explains`. Reading, not acting: no ceiling, no mode, no grant, no reach — it changes nothing
/// and spends nothing, so it takes none of what `app.act` holds a call to. Read on the RPC thread,
/// spoken on the UI one, like everything else the registry owns.
pub(super) fn answer(who: Option<Caller>, params: &Value) -> Result<Value, ServiceError> {
    let action = params["action"].as_str().unwrap_or("").trim().to_string();
    if action.is_empty() {
        return Err(refusal("app.explain needs a non-empty `action`".into()));
    }
    let args = params.get("args").cloned().unwrap_or_else(|| serde_json::json!({}));
    on_ui_thread(who, move |reg| {
        reg.explain(&action, &args).map(|explanation| {
            serde_json::json!({
                "app": reg.app_id(),
                "action": action,
                "explanation": explanation,
            })
        })
    })
    .map_err(unanswered)?
    // "This action says nothing about one call of itself" is an answer, not a transport
    // failure: -32602, so the asker draws no line instead of retrying.
    .map_err(refusal)
}
