//! Where the shell stands when a mind asks to show something to the person: who is calling, the
//! shell's own record of the turn, the lock, Private mode, and how many shows the turn has made.
//! Read from the shell's records and never from the caller, for `show_to_person` and for
//! `files_open` alike, so the two cannot disagree (#1774, #2153).

use yantrik_shell_core::apps::DesktopEntry;
use yantrik_shell_core::show_app::{Caller, Situation};

/// The caller as the shell places it, and the attached mind it believes, if any.
pub(crate) fn place<'a>(ui: &crate::App, installed: &'a [DesktopEntry]) -> (Option<crate::agents::AgentId>, Situation<'a>) {
    // An attached mind (Yantrik Mind, Hermes, Pi) is admitted only by the shell's own record: the agent
    // token it carries is believed, and it is the one issued for the person's turn in flight now.
    let attached = crate::turn_source::calling_attached_mind_in_persons_turn();
    let caller = match crate::mind_view::requester_now() {
        crate::mind_view::Requester::Person => Caller::Person,
        crate::mind_view::Requester::Mind(who) if who == "the companion" => Caller::Companion,
        crate::mind_view::Requester::Mind(_) if attached.is_some() => Caller::AttachedMind,
        crate::mind_view::Requester::Mind(_) => Caller::OtherMind,
    };
    let situation = Situation {
        caller,
        persons_turn: match caller {
            Caller::AttachedMind => attached.is_some(),
            _ => crate::turn_source::a_persons_turn_is_running(),
        },
        shown_this_turn: crate::turn_source::shown_this_turn(attached.as_ref()),
        locked: crate::control::locked_screen(ui.get_current_screen()) || crate::session_lock::lock_asked_or_up(),
        private: crate::private_mode::is_on(),
        installed,
    };
    (attached, situation)
}

/// Whether the caller is a mind in a turn the person started: the one case in which a mind may
/// show something. Anyone else is refused as they always were.
pub(crate) fn in_persons_turn(s: &Situation) -> bool {
    matches!(s.caller, Caller::Companion | Caller::AttachedMind) && s.persons_turn
}
