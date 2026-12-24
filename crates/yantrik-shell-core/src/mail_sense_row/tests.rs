//! Each row of the words table, with the status that produces it.

use super::*;

fn on() -> Status {
    Status {
        switch: Switch::On,
        accounts_on_file: Some(1),
        accounts: Some(1),
        last_check: Some(1_000),
        now: 1_000 + 180,
        running: true,
        ..Status::off()
    }
}

#[test]
fn no_mail_account_cannot_be_turned_on() {
    let v = view(&Status {
        accounts_on_file: Some(0),
        ..Status::off()
    });
    assert_eq!(
        (v.title, v.line.as_str(), v.on, v.enabled),
        (
            "Start work from my mail",
            "Add a mail account in Email first.",
            false,
            false
        )
    );
}

#[test]
fn an_unknown_count_is_the_normal_row_and_never_zero() {
    for known in [None, Some(1), Some(3)] {
        let v = view(&Status {
            accounts_on_file: known,
            ..Status::off()
        });
        assert_eq!(
            (v.line.as_str(), v.enabled, v.on),
            ("Off. Yantrik does not check your mail.", true, false),
            "{known:?}"
        );
    }
}

#[test]
fn off() {
    let v = view(&Status::off());
    assert_eq!(v.line, "Off. Yantrik does not check your mail.");
    assert!(v.enabled && !v.on && v.extra.is_empty() && v.sheet == Sheet::None);
}

#[test]
fn the_press_to_turn_on_is_a_sheet_with_the_words() {
    let v = view(&Status {
        sheet: Sheet::TurnOn,
        ..Status::off()
    });
    assert_eq!(v.sheet, Sheet::TurnOn);
    assert_eq!(
        v.sheet_text,
        "Yantrik will check your mail every five minutes while this desktop is unlocked. It looks at who wrote, when, the subject line and whom you have written to in the last year, and keeps a list of these on this computer until you turn this off. New mail that may matter is read once by an AI model on this computer or on your own network, never by one in the cloud, and its text is not kept. What needs you shows up in For you. It does not send, move or delete anything, and mail that is already there raises nothing."
    );
    assert_eq!((v.confirm, v.cancel), ("Turn on", "Not now"));
}

#[test]
fn turning_on_cannot_be_pressed_only_while_it_is_really_in_flight() {
    let v = view(&Status {
        switch: Switch::TurningOn,
        in_flight: true,
        ..Status::off()
    });
    assert_eq!(
        (v.line.as_str(), v.enabled, v.on),
        ("Turning on…", false, false)
    );
}

/// Round 2, blocker 3: a turning-on that nothing is doing must not lock the row.
#[test]
fn a_turning_on_nobody_is_doing_says_so_and_can_be_turned_off() {
    let v = view(&Status {
        switch: Switch::TurningOn,
        in_flight: false,
        ..Status::off()
    });
    assert_eq!(
        v.line,
        "Turning on has not finished. Nothing is being read. Turn it off to start clean."
    );
    assert!(v.enabled && v.on, "Off can always be pressed");
}

#[test]
fn a_turning_off_nobody_is_doing_says_so_and_can_be_pressed_again() {
    let v = view(&Status {
        switch: Switch::TurningOff,
        in_flight: false,
        ..on()
    });
    assert_eq!(
        v.line,
        "Turning off has not finished. Nothing is being read. Turn it off again to finish."
    );
    assert!(v.enabled && v.on);
    assert!(!v.line.contains("Try again"));
}

#[test]
fn on_that_is_not_checking_does_not_say_on() {
    let v = view(&Status {
        running: false,
        ..on()
    });
    assert_eq!(
        v.line,
        "On, but it is not checking. Turn it off and on again."
    );
    assert!(v.enabled && v.on);
    // Not even when paused words would apply.
    assert_eq!(
        view(&Status {
            running: false,
            private_mode: true,
            ..on()
        })
        .line,
        v.line
    );
}

#[test]
fn a_refusal_goes_when_it_is_no_longer_true() {
    let said = |s: Status| view(&s).extra;
    assert_eq!(
        said(Status {
            refusal: Some(Refusal::Busy),
            in_flight: false,
            ..Status::off()
        }),
        ""
    );
    assert_eq!(
        said(Status {
            refusal: Some(Refusal::Busy),
            in_flight: true,
            switch: Switch::TurningOn,
            ..Status::off()
        }),
        "A change is already in progress. Try again in a moment."
    );
    assert_eq!(
        said(Status {
            refusal: Some(Refusal::Cleaning),
            cleanup_pending: false,
            ..Status::off()
        }),
        ""
    );
    assert_eq!(
        said(Status {
            refusal: Some(Refusal::NoAccount),
            accounts_on_file: Some(2),
            ..Status::off()
        }),
        ""
    );
    // A sentence about a change that did not happen is not said once the row is On and checking.
    assert_eq!(
        said(Status {
            refusal: Some(Refusal::Other(
                "The mail service did not turn the mail sense on.".into()
            )),
            ..on()
        }),
        ""
    );
}
#[test]
fn on_says_when_a_finished_check_was_and_how_many_accounts() {
    let v = view(&on());
    assert_eq!(v.line, "On. Checked 3 minutes ago · 1 account");
    assert!(v.on && v.enabled && v.extra.is_empty());
    assert_eq!(
        view(&Status {
            accounts: Some(2),
            ..on()
        })
        .line,
        "On. Checked 3 minutes ago · 2 accounts"
    );
}

#[test]
fn on_never_dates_a_check_that_has_not_finished() {
    let v = view(&Status {
        last_check: None,
        accounts: None,
        ..on()
    });
    assert_eq!(v.line, "On. Not checked yet");
    assert!(!v.line.contains("ago"));
}

#[test]
fn how_long_ago() {
    assert_eq!(ago(0), "just now");
    assert_eq!(ago(59), "just now");
    assert_eq!(ago(-5), "just now");
    assert_eq!(ago(60), "1 minute ago");
    assert_eq!(ago(3599), "59 minutes ago");
    assert_eq!(ago(3600), "1 hour ago");
    assert_eq!(ago(7200), "2 hours ago");
    assert_eq!(ago(86_400 * 4), "4 days ago");
}

#[test]
fn on_with_notes_not_shown_yet() {
    assert_eq!(
        view(&Status {
            unseen: Some(4),
            ..on()
        })
        .extra,
        "4 notes from mail it has not shown you yet"
    );
    assert_eq!(
        view(&Status {
            unseen: Some(1),
            ..on()
        })
        .extra,
        "1 note from mail it has not shown you yet"
    );
    assert_eq!(
        view(&Status {
            unseen: Some(0),
            ..on()
        })
        .extra,
        "",
        "nothing to say is not said"
    );
    assert_eq!(
        view(&Status {
            unseen: None,
            ..on()
        })
        .extra,
        "",
        "not known is not said"
    );
}

#[test]
fn on_with_trouble_says_one_plain_line_and_never_a_cause() {
    let v = view(&Status {
        trouble: true,
        unseen: Some(4),
        ..on()
    });
    assert_eq!(v.line, "On. Checked 3 minutes ago · 1 account");
    assert_eq!(v.extra, "4 notes from mail it has not shown you yet\nYantrik couldn't check all your mail. Open Email to check your accounts.");
    assert_eq!(
        view(&Status {
            trouble: true,
            ..on()
        })
        .extra,
        "Yantrik couldn't check all your mail. Open Email to check your accounts."
    );
}

#[test]
fn private_mode_and_lock_say_paused_and_off_still_works() {
    let p = view(&Status {
        private_mode: true,
        ..on()
    });
    assert_eq!(p.line, "Paused while Private mode is on.");
    assert!(p.on && p.enabled, "pressing Off must still work");
    let l = view(&Status {
        locked: true,
        ..on()
    });
    assert_eq!(l.line, "Paused while this desktop is locked.");
    assert!(l.on && l.enabled);
    assert_eq!(
        view(&Status {
            private_mode: true,
            locked: true,
            ..on()
        })
        .line,
        "Paused while Private mode is on."
    );
    // The off sheet is the same while paused.
    let sheet = view(&Status {
        private_mode: true,
        sheet: Sheet::TurnOff,
        sheet_unseen: Some(2),
        ..on()
    });
    assert_eq!((sheet.confirm, sheet.cancel), ("Turn off", "Keep on"));
}

#[test]
fn the_off_sheet_shows_the_count_it_was_given_and_none_when_absent() {
    assert_eq!(
        off_sheet(Some(12)),
        "Turning this off stops mail checks and clears the mail index. 12 unseen notes you haven't acted on will be removed. Your emails and notes you've seen or acted on stay."
    );
    assert!(off_sheet(Some(1)).contains("1 unseen note you haven't acted on will be removed."));
    assert!(off_sheet(Some(0)).contains("No unseen notes will be removed."));
    let none = off_sheet(None);
    assert_eq!(
        none,
        "Turning this off stops mail checks and clears the mail index. Unseen notes you haven't acted on will be removed. Your emails and notes you've seen or acted on stay."
    );
    assert!(
        !none.chars().any(|c| c.is_ascii_digit()),
        "no number when the count cannot be read"
    );
    let v = view(&Status {
        sheet: Sheet::TurnOff,
        sheet_unseen: Some(12),
        ..on()
    });
    assert_eq!(v.sheet_text, off_sheet(Some(12)));
}

#[test]
fn after_off_the_visit_says_what_was_removed_then_the_plain_line() {
    assert_eq!(
        view(&Status {
            removed: Some(12),
            ..Status::off()
        })
        .line,
        "Off. 12 notes removed."
    );
    assert_eq!(
        view(&Status {
            removed: Some(1),
            ..Status::off()
        })
        .line,
        "Off. 1 note removed."
    );
    assert_eq!(
        view(&Status {
            removed: Some(0),
            ..Status::off()
        })
        .line,
        "Off. No notes removed."
    );
    assert_eq!(
        view(&Status {
            removed: None,
            ..Status::off()
        })
        .line,
        "Off. Yantrik does not check your mail.",
        "absent stays absent: nothing is predicted"
    );
}

#[test]
fn cleanup_pending_cannot_be_turned_on() {
    let v = view(&Status {
        cleanup_pending: true,
        removed: Some(3),
        ..Status::off()
    });
    assert_eq!(v.line, "Off. Removing what it had noted has not finished; it will be tried again when the desktop starts.");
    assert!(!v.enabled && !v.on);
}

#[test]
fn turning_off_in_flight_cannot_be_pressed_and_is_still_on() {
    let v = view(&Status {
        switch: Switch::TurningOff,
        in_flight: true,
        ..on()
    });
    assert_eq!(
        (v.line.as_str(), v.enabled, v.on),
        ("Turning off…", false, true)
    );
}

#[test]
fn while_on_the_services_own_answer_wins_over_the_file() {
    let v = view(&Status {
        accounts_on_file: Some(2),
        accounts: Some(0),
        ..on()
    });
    assert_eq!(v.line, "Add a mail account in Email first.");
    assert!(v.on && v.enabled, "Off can always be pressed");
    // and a file that says none does not say it while the service has answered with some
    let v = view(&Status {
        accounts_on_file: Some(0),
        accounts: Some(1),
        ..on()
    });
    assert_eq!(v.line, "On. Checked 3 minutes ago · 1 account");
}

#[test]
fn a_state_that_cannot_be_read_says_so_and_can_still_be_turned_off() {
    let v = view(&Status {
        readable: false,
        ..Status::off()
    });
    assert!(v.line.starts_with("The setting could not be read"));
    assert!(v.enabled && v.on);
}

#[test]
fn a_refusal_is_said_in_the_rows_own_sentence() {
    let said = |r: Refusal| {
        view(&Status {
            refusal: Some(r),
            in_flight: true,
            cleanup_pending: true,
            ..Status::off()
        })
        .extra
    };
    assert_eq!(
        said(Refusal::Busy),
        "A change is already in progress. Try again in a moment."
    );
    assert_eq!(
        said(Refusal::Cleaning),
        "Removing what it had noted has not finished yet. Try again in a moment."
    );
    assert_eq!(
        said(Refusal::Other(
            "The mail service did not turn the mail sense on.".into()
        )),
        "The mail service did not turn the mail sense on."
    );
    // With no account known the line already says it: not said twice.
    let v = view(&Status {
        accounts_on_file: Some(0),
        refusal: Some(Refusal::NoAccount),
        ..Status::off()
    });
    assert_eq!(
        (v.line.as_str(), v.extra.as_str()),
        ("Add a mail account in Email first.", "")
    );
    // With the count unknown, the service's answer is what says it.
    let v = view(&Status {
        refusal: Some(Refusal::NoAccount),
        ..Status::off()
    });
    assert_eq!(
        (v.line.as_str(), v.extra.as_str()),
        (
            "Off. Yantrik does not check your mail.",
            "Add a mail account in Email first."
        )
    );
}

/// The status holds counts, a time and flags, and the view is made of those and of fixed sentences: an address
/// handed to the only free-text field (`Refusal::Other`, a Machine sentence) is the caller's, and the shell hands
/// it only the Machine's own fixed refusals. Nothing else in a `Status` is a string.
#[test]
fn no_free_text_reaches_the_row_but_a_fixed_refusal() {
    let src = include_str!("../mail_sense_row.rs");
    let status = &src[src.find("pub struct Status {").unwrap()..];
    let status = &status[..status.find("\n}\n").unwrap()];
    assert!(
        !status.contains("String") && !status.contains("&str"),
        "a string in the status:\n{status}"
    );
    assert!(status.contains("pub refusal: Option<Refusal>"));
}

/// The switch and both buttons of the sheet are pointer-only (the source check, as for Try again; the click test
/// is `slint_parity` in `yantrik-ui-kit`, which compiles this very file): nothing a mind can draw or press.
#[test]
fn the_switch_and_both_sheet_buttons_are_pointer_only() {
    let src = include_str!("../../../yantrik-ui-slint/ui/components/initiative_settings.slint");
    // The text of the YSwitch / YButton whose body holds `needle`: from its opener to the brace at its indent.
    let block = |needle: &str| {
        let at = src
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` is no longer in the row"));
        let from = [src[..at].rfind("YSwitch {"), src[..at].rfind("YButton {")]
            .into_iter()
            .flatten()
            .max()
            .expect("a control opens before it");
        let line_start = src[..from].rfind('\n').map_or(0, |n| n + 1);
        let indent = " ".repeat(from - line_start);
        let end = from
            + src[from..]
                .find(&format!("\n{indent}}}"))
                .expect("the control closes");
        src[from..end].to_string()
    };
    let switch = block("label: \"Start work from my mail\";");
    assert!(
        switch.starts_with("YSwitch") && switch.contains("pointer-only: true;"),
        "the switch:\n{switch}"
    );
    for clicked in [
        "InitiativeState.mail-sense-cancel();",
        "InitiativeState.mail-sense-confirm();",
    ] {
        let b = block(clicked);
        assert!(
            b.starts_with("YButton") && b.contains("pointer-only: true;"),
            "the sheet's button for {clicked}:\n{b}"
        );
    }
    // Nothing else presses it: no other caller of the three callbacks, no accessibility action, no focus tricks.
    for callback in [
        "mail-sense-switch()",
        "mail-sense-confirm()",
        "mail-sense-cancel()",
    ] {
        assert_eq!(
            src.matches(&format!("InitiativeState.{callback};")).count(),
            1,
            "{callback} has one caller"
        );
    }
    let row = &src[src.find("label: \"Start work from my mail\"").unwrap() - 400
        ..src.find("for row in InitiativeState.families").unwrap()];
    for banned in [
        "accessible-action",
        "forward-focus",
        ".focus()",
        "key-pressed",
    ] {
        assert!(!row.contains(banned), "the row must not use `{banned}`");
    }
    assert_eq!(row.matches("pointer-only: true;").count(), 3);
}

// ---- round 2, blocker 1: a click meant for something else is not the person's consent ---------------

const GUARD: std::time::Duration = std::time::Duration::from_millis(700);
fn ms(n: u64) -> std::time::Duration {
    std::time::Duration::from_millis(n)
}

#[test]
fn turn_on_is_refused_when_the_shell_has_just_come_forward() {
    assert_eq!(
        turn_on_press(Some(ms(5_000)), false, true, GUARD),
        Press::Refuse
    );
}

#[test]
fn turn_on_is_refused_within_the_guard_of_the_sheet_being_drawn() {
    assert_eq!(
        turn_on_press(Some(ms(699)), false, false, GUARD),
        Press::Refuse
    );
    assert_eq!(
        turn_on_press(Some(ms(700)), false, false, GUARD),
        Press::Take
    );
    assert_eq!(
        turn_on_press(Some(ms(10_000)), false, false, GUARD),
        Press::Take
    );
}

#[test]
fn a_sheet_that_was_never_drawn_takes_no_press() {
    assert_eq!(turn_on_press(None, false, false, GUARD), Press::Close);
}

#[test]
fn a_shell_that_came_forward_after_the_sheet_was_drawn_closes_it() {
    assert_eq!(
        turn_on_press(Some(ms(60_000)), true, false, GUARD),
        Press::Close
    );
    assert_eq!(
        turn_on_press(Some(ms(60_000)), true, true, GUARD),
        Press::Close
    );
}

#[test]
fn the_sheet_closes_when_the_shell_is_not_in_front() {
    assert!(sheet_stays_open(Some("Yantrik"), "Yantrik"));
    assert!(
        sheet_stays_open(None, "Yantrik"),
        "a front that is not followed cannot say it left"
    );
    assert!(!sheet_stays_open(Some("Firefox"), "Yantrik"));
}

/// Round 4: if the note for the cards of mail cannot be written, the row says so, in those words.
#[test]
fn a_disk_that_cannot_be_written_is_said_on_the_row() {
    let mut s = Status::off();
    assert!(view(&s).extra.is_empty());
    s.cards_unwritable = true;
    assert_eq!(view(&s).extra, "Mail cards are off: this computer's disk cannot be written");
    s.switch = Switch::On;
    s.running = true;
    assert_eq!(view(&s).extra, CARDS_UNWRITABLE, "also with the switch on, where the cards are the ones not asked for");
}
