//! A person-asked "show": the one act that puts an app in front of the person for a Mind
//! (#1774, part of #1765).
//!
//! A Mind gets no window of an app (#978): it drives apps through their actions and `os_describe`.
//! That stays. But when the person typed or said "open Notes" in the Lens, it is the person who
//! wants to see Notes, and the Mind has no way to say so. `shell.show_to_person` is that way, and nothing
//! more: it does what pressing the app's dock icon does (launch, or raise the existing window),
//! on the person's own display, for the person's own instance. The Mind is handed no window
//! handle and no screen.
//!
//! It is allowed only while a turn the person started is in flight, as the shell recorded it
//! (never anything the caller claims), at most [`MAX_PER_TURN`] times in one turn, never on the
//! lock screen, never in Private mode, and never for an app that is not installed. It is graded
//! `safe`: it is what the person asked, it changes nothing, and closing the window undoes it.
//!
//! This module is the decision, pure, so it is tested without a window. The shell's action
//! (`yantrik-ui`'s control surface) asks it and then does the dock's launch.

use crate::apps::DesktopEntry;

/// How many apps one person-started turn may show. "Open Notes and Calendar" is two.
pub const MAX_PER_TURN: u32 = 3;

/// Who is calling the shell's `show_to_person`, as the shell itself placed them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// The person's own `yos`.
    Person,
    /// The built-in Mind, which answers the person's Lens turns.
    Companion,
    /// An attached mind (Yantrik Mind, Hermes, Pi) whose agent token the shell believes and is the one
    /// issued for the person's turn in flight; `persons_turn` is then that turn, not the companion's.
    AttachedMind,
    /// An agent, a recipe, a scheduled job or any other program the shell classes as a Mind.
    OtherMind,
}

/// What the shell knows at the moment of the call.
#[derive(Debug, Clone, Copy)]
pub struct Situation<'a> {
    pub caller: Caller,
    /// The shell's own record that a turn the person started is being answered now.
    pub persons_turn: bool,
    /// Shows made so far in this turn.
    pub shown_this_turn: u32,
    /// The lock screen is up.
    pub locked: bool,
    /// Private mode is on.
    pub private: bool,
    /// The catalogue of installed apps.
    pub installed: &'a [DesktopEntry],
}

/// What to show, and what to tell the person about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The catalogue entry's id, which the dock launches by.
    pub app_id: String,
    /// The name the person knows the app by.
    pub name: String,
    /// The receipt line the turn carries.
    pub receipt: String,
}

fn canon(s: &str) -> String {
    s.trim().to_lowercase().replace([' ', '-'], "_")
}

/// The one line the turn carries when an app was shown.
pub fn receipt_line(name: &str) -> String {
    format!("Opened {name} for you")
}

/// The refusal for a call outside a turn the person started.
pub const NO_PERSONS_TURN: &str = "show_to_person opens an app on the person's own screen, and only for something they just asked for in their own turn. \
Nobody asked for this one (it is unprompted, scheduled or another agent's hand-off), so nothing was opened.";

/// Find the installed app the person means by `name`: its id, surface or alias, in any spelling.
fn find<'a>(name: &str, installed: &'a [DesktopEntry]) -> Option<&'a DesktopEntry> {
    let want = canon(name);
    if want.is_empty() {
        return None;
    }
    let bare = want.strip_prefix("yantrik_").unwrap_or(&want).to_string();
    installed.iter().find(|e| {
        let id = canon(&e.app_id);
        id == want
            || id.strip_prefix("yantrik_") == Some(bare.as_str())
            || e.surface.as_deref().is_some_and(|s| canon(s) == want)
            || e.aliases.iter().any(|a| canon(a) == want)
            || (!e.name.is_empty() && canon(&e.name) == want)
    })
}

/// The checks every person-asked show shares, an app or a file: the lock, Private mode, a turn the
/// person started, and the few a turn may show. `Err` is a sentence a Mind relays to the person.
pub fn gate(s: &Situation) -> Result<(), String> {
    // The checks run from the one that needs no input of the caller's to the ones that do.
    if s.locked {
        return Err("The desktop is locked, so nothing was opened.".into());
    }
    if s.private {
        return Err("Private mode is on, so nothing was opened.".into());
    }
    match s.caller {
        Caller::Person => {}
        Caller::Companion | Caller::AttachedMind if s.persons_turn => {}
        _ => return Err(NO_PERSONS_TURN.into()),
    }
    if s.shown_this_turn >= MAX_PER_TURN {
        return Err(format!(
            "{MAX_PER_TURN} things have already been shown in this turn, which is the most; nothing more was opened."
        ));
    }
    Ok(())
}

/// Whether `show_to_person` may open `name` now. `Err` is a sentence a Mind relays to the person.
pub fn decide(name: &str, s: &Situation) -> Result<Shown, String> {
    gate(s)?;
    let Some(entry) = find(name, s.installed) else {
        return Err(format!("`{}` is not installed on this machine, so nothing was opened.", name.trim()));
    };
    let shown = if entry.name.is_empty() { entry.app_id.clone() } else { entry.name.clone() };
    Ok(Shown { app_id: entry.app_id.clone(), receipt: receipt_line(&shown), name: shown })
}

/// The answer that settles an open, in words that need no second look (#1882). Said as the launch is
/// made, so it says "coming up", never that it is already there.
pub fn in_front_line(name: &str) -> String {
    format!("{name} is coming up in front of the person now; nothing more to do for that.")
}

/// The app a `show_to_person` call names, from the three arguments minds send: `name` is the
/// argument; `target` and `app` are what they reach for, and are the same argument. Two that
/// disagree are refused, in one sentence that says what to send.
pub fn name_argument(name: Option<&str>, target: Option<&str>, app: Option<&str>) -> Result<String, String> {
    let said: Vec<&str> = [name, target, app].into_iter().flatten().map(str::trim).filter(|v| !v.is_empty()).collect();
    match said.as_slice() {
        [] => Err("show_to_person needs `name`, the app to show, e.g. {\"name\": \"notes\"}; nothing was opened.".into()),
        [first, rest @ ..] if rest.iter().all(|v| canon(v) == canon(first)) => Ok((*first).to_string()),
        _ => Err("show_to_person takes one app, as `name`, e.g. {\"name\": \"notes\"}; nothing was opened.".into()),
    }
}

/// What `open_app` adds to its refusal for a Mind when the turn is the person's: the next step
/// that does give them the app.
pub fn open_app_hint(name: &str) -> String {
    format!("To show {name} to the person, who asked for it in their own turn, use `show_to_person`.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str) -> DesktopEntry {
        DesktopEntry { app_id: id.into(), name: name.into(), exec: format!("{id} %f"), ..Default::default() }
    }

    fn base(installed: &[DesktopEntry]) -> Situation<'_> {
        Situation { caller: Caller::Companion, persons_turn: true, shown_this_turn: 0, locked: false, private: false, installed }
    }

    #[test]
    fn a_persons_turn_shows_the_installed_app_with_a_receipt() {
        let apps = [entry("yantrik-notes", "Notes")];
        for spelling in ["notes", "Notes", "yantrik-notes", " NOTES "] {
            let shown = decide(spelling, &base(&apps)).expect(spelling);
            assert_eq!(shown.app_id, "yantrik-notes");
            assert_eq!(shown.receipt, "Opened Notes for you");
        }
    }

    #[test]
    fn it_is_refused_without_a_turn_the_person_started() {
        let apps = [entry("yantrik-notes", "Notes")];
        for caller in [Caller::Companion, Caller::AttachedMind, Caller::OtherMind] {
            let s = Situation { caller, persons_turn: false, ..base(&apps) };
            assert!(decide("notes", &s).unwrap_err().contains("Nobody asked"));
        }
        // Another agent inside the person's turn is a hand-off, not the person's ask.
        let s = Situation { caller: Caller::OtherMind, persons_turn: true, ..base(&apps) };
        assert!(decide("notes", &s).is_err());
    }

    #[test]
    fn an_attached_mind_in_the_persons_turn_is_shown_and_outside_it_is_not() {
        let apps = [entry("yantrik-notes", "Notes")];
        let inside = Situation { caller: Caller::AttachedMind, persons_turn: true, ..base(&apps) };
        assert_eq!(decide("notes", &inside).unwrap().receipt, "Opened Notes for you");
        let outside = Situation { persons_turn: false, ..inside };
        assert!(decide("notes", &outside).unwrap_err().contains("Nobody asked"));
        assert!(decide("notes", &Situation { locked: true, ..inside }).is_err());
        assert!(decide("notes", &Situation { shown_this_turn: MAX_PER_TURN, ..inside }).is_err());
    }

    #[test]
    fn name_target_and_app_are_one_argument() {
        assert_eq!(name_argument(Some("notes"), None, None).unwrap(), "notes");
        assert_eq!(name_argument(None, Some(" notes "), None).unwrap(), "notes");
        assert_eq!(name_argument(None, None, Some("Notes")).unwrap(), "Notes");
        assert_eq!(name_argument(Some("notes"), Some("Notes"), Some("notes")).unwrap(), "notes");
        assert_eq!(name_argument(Some(""), Some("notes"), None).unwrap(), "notes");
        let none = name_argument(None, Some("  "), None).unwrap_err();
        assert!(none.contains("`name`") && none.contains("nothing was opened"));
        let two = name_argument(Some("notes"), Some("email"), None).unwrap_err();
        assert!(two.contains("one app"));
    }

    #[test]
    fn the_answer_settles_it() {
        let said = in_front_line("Notes");
        assert!(said.starts_with("Notes is coming up") && said.contains("nothing more to do"), "{said}");
        assert!(!said.contains("is open"), "the window is not there yet: {said}");
    }

    #[test]
    fn it_is_refused_on_the_lock_screen_and_in_private_mode() {
        let apps = [entry("yantrik-notes", "Notes")];
        let locked = Situation { locked: true, ..base(&apps) };
        assert!(decide("notes", &locked).unwrap_err().contains("locked"));
        let private = Situation { private: true, ..base(&apps) };
        assert!(decide("notes", &private).unwrap_err().contains("Private mode"));
    }

    #[test]
    fn an_app_that_is_not_installed_is_refused() {
        let apps = [entry("yantrik-notes", "Notes")];
        let err = decide("calendar", &base(&apps)).unwrap_err();
        assert!(err.contains("not installed"), "{err}");
        assert!(decide("", &base(&apps)).is_err());
    }

    #[test]
    fn a_turn_shows_at_most_a_few() {
        let apps = [entry("yantrik-notes", "Notes")];
        assert!(decide("notes", &Situation { shown_this_turn: MAX_PER_TURN - 1, ..base(&apps) }).is_ok());
        assert!(decide("notes", &Situation { shown_this_turn: MAX_PER_TURN, ..base(&apps) }).is_err());
    }

    #[test]
    fn the_limit_of_a_turn_counts_things_not_apps() {
        let apps = [entry("yantrik-notes", "Notes")];
        let full = Situation { shown_this_turn: MAX_PER_TURN, ..base(&apps) };
        let said = gate(&full).unwrap_err();
        assert!(said.contains("things") && !said.contains("apps"), "{said}");
    }

    #[test]
    fn the_person_own_yos_needs_no_turn() {
        let apps = [entry("yantrik-notes", "Notes")];
        let s = Situation { caller: Caller::Person, persons_turn: false, ..base(&apps) };
        assert!(decide("notes", &s).is_ok());
    }
}
