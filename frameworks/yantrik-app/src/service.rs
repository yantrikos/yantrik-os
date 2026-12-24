//! The service start: an instance with no window, started for an agent (design #978, step 1).
//!
//! An agent's act or describe on an app that is not running used to be told to open it, and a
//! Mind that opened it got a window of its own in Mind View. Now the shell starts the app's one
//! instance on the person's display with [`FLAG`] and no window, from the person's session, and
//! the agent is answered by the instance. Such an instance:
//! - loads its store and serves intents and `describe` (`App::start_service`), and does nothing
//!   the person sees: `App::start` and the launch wait for the person's first window;
//! - never hands a launch to a running copy, and never shows a window until the person's launch
//!   asks for one: the person's launch then presents a native window of the instance, on the
//!   person's display, as for any running copy;
//! - stays windowless after the person's last window closes for as long as agents use it, and
//!   ends once none has for [`IDLE`].
//!
//! Only the shell starts one. A launch drawn for a Mind (`YANTRIK_FOR_MIND`, or a display that is
//! not the person's) never becomes the instance (`refuse_minds_launch`): the instance is always
//! on the person's display.

use std::ffi::OsString;
use std::time::Duration;

/// The command-line flag of a service start.
pub const FLAG: &str = "--service";

/// How long an instance with no window ends after the last time an agent used it (and after it
/// was started, when none has).
pub const IDLE: Duration = Duration::from_secs(300);

/// `args` without [`FLAG`], and whether it was there. The flag is the first argument or not at
/// all: one anywhere else is an argument like any other and is refused as an option.
pub fn split_flag(mut args: Vec<OsString>) -> (bool, Vec<OsString>) {
    if args.first().is_some_and(|a| a == FLAG) {
        args.remove(0);
        (true, args)
    } else {
        (false, args)
    }
}

/// The key of the line an app with no window puts in every answer to an act on it and in its
/// `describe` state (#1928).
pub const NO_WINDOW_KEY: &str = "no_window";

/// The one line an app with no window of the person's on screen says in every answer and in its
/// `describe`: an act that settled on "the tab is active" or "the note is open" has not put
/// anything in front of the person, and a mind that read only "done" told them it had (#1928).
///
/// It names the next step the rules leave, and no other. The instance is the person's, on their
/// display, and shows no window at an agent's word (`present` refuses an agent, #239; a start for
/// an agent shows nothing, #978), so the line does not send an agent to raise it itself: the
/// desktop's `open_app` does that in a turn the person started (`show_to_person`, #1774), which is
/// the person's own launch handed to this instance.
pub fn no_window_line(app_id: &str) -> String {
    format!(
        "no window of this app is on screen; `open_app` with name `{app_id}` puts it there, in a turn the person \
         started, and nothing is on screen for them until it does"
    )
}

/// The app's own summary with the same fact in front of it.
pub fn not_on_screen(app_id: &str, summary: &str) -> String {
    format!("NOT ON THE PERSON'S SCREEN (`open_app` with name `{app_id}` shows it). {summary}")
}

/// What a launch drawn for a Mind is told, by an app that will not become its window or its
/// instance: the one next step, as the shell's own refusal says it, with the name the person
/// calls the app by ('Notes', 'Photos'), from the one list of the framework's apps.
pub fn refuse_minds_launch(app_id: &str) -> String {
    yantrik_ipc_contracts::mind_view::refused_for_minds(
        yantrik_ipc_contracts::framework_apps::name_of(app_id),
        app_id,
    )
}

/// The refusal a copy of the app `app_id` gives when it is drawn for a Mind ('for_mind': the
/// launch marker, or a display that is a Mind's), service start or not. A copy never becomes the
/// instance on a Mind's display: the instance is always on the person's, started by the shell
/// from the person's session, which carries no marker and runs on the person's display. So a
/// `--service` copy that is drawn for a Mind is not the shell's, and is refused like any other.
pub fn start_refusal(app_id: &str, for_mind: bool) -> Option<String> {
    for_mind.then(|| refuse_minds_launch(app_id))
}

/// What an app that lives only inside Mind View ([`crate::app::App::ON_MINDS_DISPLAY`]) says when
/// it is started anywhere else: on the person's display it is not the room's wall, and it does
/// not become the instance.
pub fn refuse_off_minds_display(app_id: &str) -> String {
    format!(
        "{} runs inside Mind View only, and is not started on the person's desktop.",
        yantrik_ipc_contracts::framework_apps::name_of(app_id)
    )
}

/// Whether `profile` names a Mind's window instance: `i<N>`, N in ASCII digits with no leading
/// zero, from 2 to 9999. This is the one rule, as the shell's `open_for_mind` names the profile
/// (`i2`): `i1` is not a Mind's, `i02` and `i+2` are not numbers it writes.
pub fn is_mind_window_profile(profile: &str) -> bool {
    let Some(digits) = profile.strip_prefix('i') else { return false };
    !digits.is_empty()
        && digits.len() <= 4
        && !digits.starts_with('0')
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits.parse::<u32>().is_ok_and(|n| (2..=9999).contains(&n))
}

/// The refusal for a start of the app `app_id` on a display that `for_mind` says is, or is not, a
/// Mind's. An app that lives in Mind View is refused anywhere else; every other app is refused
/// there ([`start_refusal`]), except an app that has Mind windows ([`crate::app::App::MIND_WINDOWS`])
/// started as one: `profile` is a Mind window's (`is_mind_window_profile`). The person's instance
/// (no profile) drawn for a Mind, any other profile, and any other app stay refused.
pub fn start_refusal_for(
    app_id: &str,
    for_mind: bool,
    on_minds_display: bool,
    mind_windows: bool,
    profile: &str,
) -> Option<String> {
    if on_minds_display {
        (!for_mind).then(|| refuse_off_minds_display(app_id))
    } else if for_mind && mind_windows && is_mind_window_profile(profile) {
        None
    } else {
        start_refusal(app_id, for_mind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_flag_is_taken_only_as_the_first_argument() {
        assert_eq!(split_flag(os(&["--service"])), (true, vec![]));
        assert_eq!(split_flag(os(&["--service", "a.md"])), (true, os(&["a.md"])));
        assert_eq!(split_flag(os(&["a.md", "--service"])), (false, os(&["a.md", "--service"])));
        assert_eq!(split_flag(vec![]), (false, vec![]));
    }

    /// An app of the person's is refused on a Mind's display, and the Mind desk, which lives
    /// there, is refused everywhere else (#1023).
    #[test]
    fn the_desk_starts_in_mind_view_and_other_apps_do_not() {
        assert!(start_refusal_for("notes", true, false, false, "default").is_some(), "an app of the person's, on a Mind's display");
        assert!(start_refusal_for("notes", false, false, false, "default").is_none());
        assert_eq!(start_refusal_for("mind-desk", true, true, false, "default"), None, "the desk, in Mind View");
        let said = start_refusal_for("mind-desk", false, true, false, "default").expect("the desk, on the person's desktop");
        assert_eq!(said, "Mind Desk runs inside Mind View only, and is not started on the person's desktop.");
    }

    #[test]
    fn a_minds_launch_is_told_the_next_step_in_the_name_the_person_knows() {
        assert_eq!(
            refuse_minds_launch("notes"),
            "Notes cannot open in your view; use its actions and os_describe notes instead."
        );
        assert_eq!(
            refuse_minds_launch("image-viewer"),
            "Photos cannot open in your view; use its actions and os_describe image-viewer instead."
        );
        assert_eq!(
            refuse_minds_launch("calendar"),
            "Calendar cannot open in your view; use its actions and os_describe calendar instead."
        );
        // An app that is not in the list is called by its id.
        assert_eq!(
            refuse_minds_launch("unlisted"),
            "unlisted cannot open in your view; use its actions and os_describe unlisted instead."
        );
    }

    /// H1: a copy drawn for a Mind is refused whether or not it is a service start.
    #[test]
    fn a_copy_drawn_for_a_mind_is_refused_and_one_that_is_not_is_not() {
        assert!(start_refusal("notes", true).unwrap().starts_with("Notes cannot open in your view"));
        assert_eq!(start_refusal("notes", false), None);
    }

    /// A Mind's own window of an app that has them starts drawn for a Mind, as `i<N>` and nothing
    /// else; every other start drawn for a Mind stays refused with today's sentence.
    #[test]
    fn a_minds_own_terminal_window_starts_and_nothing_else_new() {
        let go = |app: &str, profile: &str| start_refusal_for(app, true, false, app == "terminal", profile);
        assert_eq!(go("terminal", "i2"), None);
        assert_eq!(go("terminal", "i9999"), None);
        let said = "Terminal cannot open in your view; use its actions and os_describe terminal instead.";
        for profile in ["default", "", "i1", "i0", "i02", "i10000", "i+2", "i2a", "I2", "i", "notes", "i-2", "i 2"] {
            assert_eq!(go("terminal", profile).as_deref(), Some(said), "profile {profile:?}");
        }
        assert!(go("notes", "i2").is_some(), "notes i2");
        // Not drawn for a Mind: unchanged.
        assert_eq!(start_refusal_for("terminal", false, false, true, "default"), None);
    }
}
