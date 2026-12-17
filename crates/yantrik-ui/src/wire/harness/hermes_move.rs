//! The personal Hermes installation can answer, but cannot act on the desktop.

use crate::harness_catalogue::{Machine, Row};
use crate::App;

const MOVE_HINT: &str = "Hermes runs as you, so move it to its own account to let it use desktop tools.";
const MOVE_CHIP: &str = "Move Hermes";

/// Give the person a way back to Minds after the explanation fades. Leave a
/// socket warning alone, and never run the move from a notification.
pub(super) fn move_notice(ui: &App, attached: bool) {
    let current = ui.get_minds_notice();
    if attached && crate::provider_handoff::hermes_needs_move() {
        if current.is_empty() {
            ui.set_minds_notice(MOVE_CHIP.into());
            crate::wire::toast::push(ui, crate::ToastData {
                id: "local:move-hermes".into(),
                app_name: "Hermes".into(),
                summary: "Settings → Minds → Move".into(),
                body: MOVE_HINT.into(),
                urgency: 1,
                icon_char: "H".into(),
                actions: Default::default(),
                thumbnail: Default::default(),
                has_thumbnail: false,
            }, 1);
        }
    } else if current.as_str() == MOVE_CHIP {
        ui.set_minds_notice("".into());
    }
}

pub(super) fn offer(row: &mut Row, machine: &Machine) {
    row.need = match machine.jobs.get(&row.id) {
        Some(job) if job.running => job.doing.clone(),
        Some(job) if !job.error.is_empty() => format!("{} {MOVE_HINT}", job.error),
        _ => MOVE_HINT.into(),
    };
    row.can_install = !row.busy;
    row.can_start = false;
    row.install_label = "Move".into();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_hermes_explains_why_and_requires_a_person() {
        assert!(MOVE_HINT.contains("runs as you"));
        assert!(MOVE_HINT.contains("move it to its own account"));
        assert!(MOVE_HINT.contains("desktop tools"));
        assert!(crate::turn_source::from_the_socket(crate::harness_install::move_hermes).is_err());
        assert_eq!(crate::harness_install::system_unit_command("install", "hermes"),
            "sudo -n /opt/yantrik/bin/yantrik-update harness install 'hermes'");
    }
}
