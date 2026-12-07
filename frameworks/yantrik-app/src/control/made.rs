//! After an `app.act` by a helper settles with something made, tell the shell (#1545, receipts).
//!
//! Called from the `app.act` branch only, never from `app.press`, so the shell's own take-back press
//! records nothing. When the caller was not the person (an agent token, or the mind account) and the
//! action's answer names an `object` and a `take_back` with the app's key, the shell is told
//! (`yantrik_ipc_transport::made`), on a thread of its own with a short timeout: the act is done, and
//! a receipt that could not be written is a warning and not a failed act.

use yantrik_ipc_transport::made;
use yantrik_surface::Caller;

/// What the app saw of the caller, as a sentence: that it was an agent or the mind account, and the
/// program the kernel names for it. Never a token.
fn caller_line(who: Option<&Caller>, by_agent: bool) -> String {
    let program = who
        .and_then(|c| std::fs::read_link(format!("/proc/{}/exe", c.pid)).ok())
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "a program the kernel would not name".into());
    format!("{} through {program}", if by_agent { "an agent" } else { "a mind" })
}

/// Tell the shell what `reply` (the answer to `action`) says was made, if the caller was a helper.
pub(crate) fn after_act(who: Option<Caller>, by_agent: bool, action: &str, reply: &serde_json::Value) {
    let mind_account = who.as_ref().is_some_and(|c| c.the_mind || yantrik_ipc_transport::mind_door::is_mind(c.uid));
    if !made::is_by_a_helper(by_agent, mind_account) {
        return;
    }
    let Some((object, key)) = made::made_in(reply) else { return };
    let (action, caller) = (action.to_string(), caller_line(who.as_ref(), by_agent));
    let _ = std::thread::Builder::new().name("yos-made".into()).spawn(move || {
        if let Err(why) = made::tell_the_shell(&made::Made { action: &action, object: &object, key: &key, caller: &caller }) {
            tracing::warn!(%why, "the shell was not told what was made");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_names_the_kind_of_caller_and_never_a_token() {
        let line = caller_line(None, true);
        assert!(line.starts_with("an agent through "), "{line}");
        assert!(caller_line(None, false).starts_with("a mind through "));
    }
}
