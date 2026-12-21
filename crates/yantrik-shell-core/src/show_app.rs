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

/// What an attached CLI agent is told when the person has not allowed the show.
pub const NO_ALLOW: &str = "The person has not allowed this, so nothing was opened. An attached agent's show needs the person's Allow on a card for this app, or Bypass.";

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
    /// A CLI coding agent the person attached with "Give it the desktop's tools" (Codex, Claude
    /// Code, Gemini; #1791). The person's turn happens in that agent's own window, which the OS
    /// cannot see, so there is no `persons_turn` to check: [`ask_first`] puts a card in its place.
    AttachedCli,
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
    /// A person's Allow, spent on exactly this call (the gate's grant: one use, bound to this app,
    /// action and arguments, created only by a pointer press). Read from the dispatch, never from
    /// anything the caller says.
    pub allowed: bool,
    /// The owner's Bypass is on now.
    pub bypass: bool,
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

/// Whether `show_to_person` may open `name` now. `Err` is a sentence a Mind relays to the person.
pub fn decide(name: &str, s: &Situation) -> Result<Shown, String> {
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
        // The shell itself asks, whatever the bridge did: an attached CLI agent's show runs only
        // with the person's Allow spent on this very call, or under the owner's Bypass. A bearer
        // token says who is calling, never that the person agreed (#1791 review).
        Caller::AttachedCli if s.allowed || s.bypass => {}
        Caller::AttachedCli => return Err(NO_ALLOW.into()),
        _ => return Err(NO_PERSONS_TURN.into()),
    }
    if s.shown_this_turn >= MAX_PER_TURN {
        return Err(format!(
            "{MAX_PER_TURN} apps have already been opened in this turn, which is the most; nothing more was opened."
        ));
    }
    let Some(entry) = find(name, s.installed) else {
        return Err(format!(
            "`{}` is not installed on this machine, so nothing was opened.",
            name.trim()
        ));
    };
    let shown = if entry.name.is_empty() {
        entry.app_id.clone()
    } else {
        entry.name.clone()
    };
    Ok(Shown {
        app_id: entry.app_id.clone(),
        receipt: receipt_line(&shown),
        name: shown,
    })
}

/// Whether the person's own say-so is needed before `decide`'s answer is acted on: an attached
/// CLI agent's show waits for a pointer-only Allow, unless the owner's Bypass is on, which applies
/// to it as to other minds. Everyone else is already gated by the person's turn.
pub fn ask_first(caller: Caller, bypass: bool) -> bool {
    caller == Caller::AttachedCli && !bypass
}

/// The card's one line: who asks, and for what.
pub fn card_line(who: &str, app_name: &str) -> String {
    format!("{who} wants to show {app_name} on your desktop")
}

/// What `open_app` adds to its refusal for a Mind when the turn is the person's: the next step
/// that does give them the app.
pub fn open_app_hint(name: &str) -> String {
    format!(
        "To show {name} to the person, who asked for it in their own turn, use `show_to_person`."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str) -> DesktopEntry {
        DesktopEntry {
            app_id: id.into(),
            name: name.into(),
            exec: format!("{id} %f"),
            ..Default::default()
        }
    }

    fn base(installed: &[DesktopEntry]) -> Situation<'_> {
        Situation {
            caller: Caller::Companion,
            persons_turn: true,
            shown_this_turn: 0,
            locked: false,
            private: false,
            allowed: false,
            bypass: false,
            installed,
        }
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
            let s = Situation {
                caller,
                persons_turn: false,
                ..base(&apps)
            };
            assert!(decide("notes", &s).unwrap_err().contains("Nobody asked"));
        }
        // Another agent inside the person's turn is a hand-off, not the person's ask.
        let s = Situation {
            caller: Caller::OtherMind,
            persons_turn: true,
            ..base(&apps)
        };
        assert!(decide("notes", &s).is_err());
    }

    #[test]
    fn an_attached_mind_in_the_persons_turn_is_shown_and_outside_it_is_not() {
        let apps = [entry("yantrik-notes", "Notes")];
        let inside = Situation {
            caller: Caller::AttachedMind,
            persons_turn: true,
            ..base(&apps)
        };
        assert_eq!(
            decide("notes", &inside).unwrap().receipt,
            "Opened Notes for you"
        );
        let outside = Situation {
            persons_turn: false,
            ..inside
        };
        assert!(decide("notes", &outside)
            .unwrap_err()
            .contains("Nobody asked"));
        assert!(decide(
            "notes",
            &Situation {
                locked: true,
                ..inside
            }
        )
        .is_err());
        assert!(decide(
            "notes",
            &Situation {
                shown_this_turn: MAX_PER_TURN,
                ..inside
            }
        )
        .is_err());
    }

    #[test]
    fn an_attached_cli_agent_needs_no_turn_but_the_shell_wants_an_allow_or_bypass() {
        let apps = [entry("yantrik-sysmon", "System Monitor")];
        let cli = Situation {
            caller: Caller::AttachedCli,
            persons_turn: false,
            ..base(&apps)
        };
        // A valid identity and no approval: refused by the shell itself.
        assert_eq!(decide("system monitor", &cli).unwrap_err(), NO_ALLOW);
        // A denied card leaves no grant, so it is the same refusal.
        assert!(decide(
            "system monitor",
            &Situation {
                allowed: false,
                bypass: false,
                ..cli
            }
        )
        .is_err());
        // The person's Allow, spent on this call.
        let allowed = Situation {
            allowed: true,
            ..cli
        };
        let shown = decide("system monitor", &allowed).unwrap();
        assert_eq!(
            card_line("Codex", &shown.name),
            "Codex wants to show System Monitor on your desktop"
        );
        // The owner's Bypass.
        assert!(decide(
            "system monitor",
            &Situation {
                bypass: true,
                ..cli
            }
        )
        .is_ok());
        assert!(ask_first(Caller::AttachedCli, false), "a card in Ask mode");
        assert!(
            !ask_first(Caller::AttachedCli, true),
            "shown without a card under Bypass"
        );
        for other in [
            Caller::Person,
            Caller::Companion,
            Caller::AttachedMind,
            Caller::OtherMind,
        ] {
            assert!(!ask_first(other, false));
        }
        // Lock and Private still refuse, with an Allow or Bypass.
        for s in [
            allowed,
            Situation {
                bypass: true,
                ..cli
            },
        ] {
            assert!(decide("system monitor", &Situation { locked: true, ..s }).is_err());
            assert!(decide("system monitor", &Situation { private: true, ..s }).is_err());
            assert!(decide("nothing", &s).is_err());
        }
        // Someone else's Allow or Bypass flag opens nothing for a caller that needs a turn.
        let other = Situation {
            caller: Caller::OtherMind,
            persons_turn: false,
            allowed: true,
            bypass: true,
            ..base(&apps)
        };
        assert!(decide("system monitor", &other).is_err());
    }

    #[test]
    fn it_is_refused_on_the_lock_screen_and_in_private_mode() {
        let apps = [entry("yantrik-notes", "Notes")];
        let locked = Situation {
            locked: true,
            ..base(&apps)
        };
        assert!(decide("notes", &locked).unwrap_err().contains("locked"));
        let private = Situation {
            private: true,
            ..base(&apps)
        };
        assert!(decide("notes", &private)
            .unwrap_err()
            .contains("Private mode"));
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
        assert!(decide(
            "notes",
            &Situation {
                shown_this_turn: MAX_PER_TURN - 1,
                ..base(&apps)
            }
        )
        .is_ok());
        assert!(decide(
            "notes",
            &Situation {
                shown_this_turn: MAX_PER_TURN,
                ..base(&apps)
            }
        )
        .is_err());
    }

    #[test]
    fn the_person_own_yos_needs_no_turn() {
        let apps = [entry("yantrik-notes", "Notes")];
        let s = Situation {
            caller: Caller::Person,
            persons_turn: false,
            ..base(&apps)
        };
        assert!(decide("notes", &s).is_ok());
    }
}
