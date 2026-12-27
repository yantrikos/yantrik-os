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

pub(super) fn summary(row: &Row) -> &'static str {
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
