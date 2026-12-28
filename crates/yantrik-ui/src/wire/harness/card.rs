//! What a person can do next. Leave the catalogue and control API's diagnostics intact.
use crate::harness_catalogue::{Row, State};

pub(super) fn order(state: State, active: bool) -> u8 {
    if active {
        0
    } else if matches!(state, State::NotInstalled | State::Installing) {
        2
    } else {
        1
    }
}

// Only translate the settle step's own reasons. A provider's free-form
// diagnostic can contain commands and paths and belongs under Details.
fn action(reason: &str) -> Option<&'static str> {
    if reason.starts_with("Yantrik Mind is set up but cannot answer yet: no model is picked") {
        Some("Choose a model in Settings → AI accounts.")
    } else if reason.starts_with("Yantrik Mind is set up but does not use your model yet.") {
        Some("Choose Use Yantrik models to connect your model.")
    } else if reason.starts_with("Yantrik Mind is set up but cannot use your model: sharing with that account is off.") {
        Some("Sharing with that account is off. Allow it in Settings → AI accounts.")
    } else if reason.starts_with("Yantrik Mind is set up but does not take over: it sends more at once") {
        Some("Yantrik Companion answers. Choose a model with more room in Settings → AI accounts.")
    } else if reason.starts_with("Yantrik Mind is set up but does not take over: the model picked takes no tools") {
        Some("Choose a model that supports tools in Settings → AI accounts.")
    } else if reason == "Yantrik Mind is set up but your model does not answer: its key was refused" {
        Some("The key was refused. Check it in Settings → AI accounts.")
    } else if reason.starts_with("Yantrik Mind is set up but your model does not answer:") {
        Some("Your model did not answer. Check the connection in Settings → AI accounts.")
    } else {
        None
    }
}

fn install_advice(id: &str, reason: &str) -> Option<&'static str> {
    if !matches!(id, "mind" | "hermes") { return None; }
    let says = crate::default_mind::says(id);
    [says.no_model, says.no_internet].into_iter().find(|s| !s.is_empty() && reason.starts_with(*s))
}

pub(super) fn summary(row: &Row) -> &'static str {
    if crate::forward_question::pending(&row.id) { return crate::forward_question::FIRST; }
    if let Some(advice) = install_advice(&row.id, &row.need) {
        return advice;
    }
    if row.id == "mind" {
        if let Some(words) = action(&row.need) {
            return words;
        }
    }
    if row.install_label == "Move" {
        return "Move Hermes to its own account to let it use desktop tools.";
    }
    if row.install_label == "Install again" && row.can_install {
        return "Installation stopped. See Details or try again.";
    }
    match row.state {
        State::NotInstalled if !row.can_install => "Unavailable on this computer. See Details.",
        State::NotInstalled if row.id == "hermes" => "Needs about 3 GB to install.",
        State::NotInstalled if row.id == "mind" => "Set up the mind included with this desktop.",
        State::NotInstalled => "Install to use this mind.",
        State::Installing => "You can keep working while this installs.",
        State::NeedsSetup => "Finish setup to use this mind. See Details.",
        State::Ready if row.id == "mind" => "Off. Starts when you choose it",
        State::Ready if row.can_start => "Start this mind to use it.",
        State::Ready => "Waiting for this mind to connect.",
        State::Starting => "Connecting to your desktop.",
        State::Failed => "See Details for what went wrong.",
        State::Attached | State::Answering if !row.need.is_empty() => "Needs attention. See Details.",
        State::Attached => "Ready to answer when you choose it.",
        State::Answering => "Answers your messages in chat.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_setup_advice_without_repeating_diagnostics() {
        use crate::default_mind_settle::why_not_answering;
        let refusal = |code: &str| why_not_answering(true, true, &Err((code.into(), "run /tmp/tool".into()))).unwrap();
        assert!(action(&refusal("private_context_not_shared")).unwrap().contains("Allow it"));
        assert!(action(&refusal("pick_too_small")).unwrap().contains("more room"));
        assert!(!action(&refusal("unknown")).unwrap().contains("/tmp"));
        assert_eq!(action("run /tmp/tool"), None);
        assert!(action(&why_not_answering(false, true, &Ok(())).unwrap()).unwrap().contains("Choose a model"));
        assert!(action(&why_not_answering(true, false, &Ok(())).unwrap()).unwrap().contains("Use Yantrik models"));
        let key = why_not_answering(true, true, &Err(("key_refused".into(), "its key was refused".into()))).unwrap();
        assert!(action(&key).unwrap().contains("refused"));
        use crate::default_mind_settle::{decide, File, Route, Say, Seen};
        let seen = Seen {
            default_is_mind: true, installed: true, file: File::Read, decided_mind: true, answered: false,
            picked: true, wired: true, route: Route::Takes, takes_tools: Some(false),
        };
        let Say::Why(reason) = decide(&seen).say else { panic!("expected a reason") };
        assert!(action(&reason).unwrap().contains("tools"));
    }

    #[test]
    fn keep_install_advice_and_strip_the_appended_command() {
        for id in ["mind", "hermes"] {
            let reason = crate::default_mind::says(id).no_model;
            assert_eq!(install_advice(id, &format!("{reason} — run /tmp/install")), Some(reason));
        }
        let offline = crate::default_mind::NO_INTERNET;
        assert_eq!(install_advice("hermes", offline), Some(offline));
        assert_eq!(install_advice("mind", "run /tmp/install"), None);
    }

    #[test]
    fn answering_then_installed_then_the_rest_with_stable_ties() {
        use State::*;
        let mut rows = [NotInstalled, Attached, Ready, Answering, NeedsSetup, Installing, Failed, Starting];
        rows.sort_by_key(|s| order(*s, *s == Answering));
        assert_eq!(
            rows,
            [Answering, Attached, Ready, NeedsSetup, Failed, Starting, NotInstalled, Installing]
        );
    }
}
