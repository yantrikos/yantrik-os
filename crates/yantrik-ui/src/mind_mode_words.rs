//! What the agent-facing `set_mind_mode` description says about each mode (#1357 round 5), kept in
//! one place so a test can hold it to what the person is told on the red confirmation.

/// The whole description of `set_mind_mode`, as published to agents.
pub(crate) fn set_mind_mode_description() -> String {
    "Choose a stricter permission mode. The modes are Plan, Ask, Auto and Bypass. Plan allows reading only. \
     Ask requires approval for sensitive actions and declared changes. Auto permits routine work and still \
     asks about dangerous or irreversible actions. Bypass asks nothing within the computer's limits. Only the \
     person can enter Bypass. The legacy value `bypass` means Auto. `bypass_all` means Bypass."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mind_mode::Mode;

    /// The agent is told the four modes by name, that only the person enters Bypass, and what the
    /// legacy value means; the person's sentence and the agent's both say Bypass asks nothing.
    #[test]
    fn the_agents_description_and_the_confirmation_say_the_same_of_full_bypass() {
        let confirmation = Mode::Bypass.meaning().to_lowercase();
        let description = set_mind_mode_description();
        assert!(confirmation.starts_with("nothing will ask"), "{confirmation}");
        assert!(description.contains("The modes are Plan, Ask, Auto and Bypass."), "{description}");
        assert!(description.contains("Bypass asks nothing within the computer's limits."), "{description}");
        assert!(description.contains("Only the person can enter Bypass."), "{description}");
        assert!(description.contains("The legacy value `bypass` means Auto. `bypass_all` means Bypass."), "{description}");
        assert!(!description.to_lowercase().contains("five modes"), "{description}");
    }

    /// Bypass asks nothing, and every place that describes it says so (#1687): the person's sentence,
    /// the menu under the mode chip, Start work's line, and none of them promises a card.
    #[test]
    fn every_description_of_bypass_says_it_asks_nothing() {
        let says = |text: &str| text.to_lowercase().contains("nothing will ask");
        assert!(says(Mode::Bypass.meaning()), "the person's sentence");
        assert!(says(crate::assistant_words::mode_words("bypass_all").1), "the shared words");
        let menu = include_str!("../../yantrik-ui-slint/ui/components/mind_mode_menu.slint").replace('\n', " ");
        assert!(says(&menu), "the mode menu's confirmation");
        assert!(menu.contains(crate::assistant_words::mode_words("plan").1));
        assert!(menu.contains(crate::assistant_words::mode_words("auto").1));
        assert!(says(&crate::wire::agents_workroom::mode_line(Mode::Bypass)), "Start work's line");
        let refusal = crate::mind_mode::lower_from_socket("nonsense").unwrap_err();
        assert!(refusal.contains("nothing is asked"), "the socket's refusal: {refusal}");
        assert!(!Mode::Bypass.meaning().contains("except before"), "no exception is promised");
    }
}
