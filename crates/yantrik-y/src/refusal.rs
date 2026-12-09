//! Which line Super+Y's refusal gets. Pure, so it is tested without a compositor.

/// Said when the key was pressed on a virtual keyboard: this program follows only the person's own.
pub(crate) const NOT_PHYSICAL_LINE: &str = "I only follow this computer's own mouse and keyboard.";

/// The line for one refusal, if its reason has one. `virtual_keyboard` is whether the reason was a
/// virtual keyboard (the only one with a line).
pub(crate) fn line_for(virtual_keyboard: bool) -> Option<&'static str> {
    virtual_keyboard.then_some(NOT_PHYSICAL_LINE)
}

impl crate::App {
    /// Version 2: Super+Y was refused. It names no window; say so in one line.
    pub(crate) fn on_refused(
        &mut self,
        reason: wayland_client::WEnum<crate::locator::zyantrik_window_locator_v1::RefusalReason>,
    ) {
        use crate::locator::zyantrik_window_locator_v1 as zl;
        crate::info(format_args!("locate: refused, reason {reason:?}"));
        let virtual_keyboard = matches!(
            reason,
            wayland_client::WEnum::Value(zl::RefusalReason::VirtualKeyboard)
        );
        if let Some(line) = line_for(virtual_keyboard) {
            self.show_line(line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virtual_keyboard_is_told_at_once() {
        assert_eq!(line_for(true), Some(NOT_PHYSICAL_LINE));
    }

    #[test]
    fn any_other_reason_says_nothing() {
        assert_eq!(line_for(false), None);
    }
}
