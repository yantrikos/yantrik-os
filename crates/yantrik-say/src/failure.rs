//! What a person reads when a step did not go through (#1931, round 4): one plain sentence for each way an act can
//! fail, said in this crate and not by whatever the app or the machine answered. What they answered is a detail for
//! the log, and is never shown: no action name, no mark of code, no address. Anything not foreseen is
//! [`UNFORESEEN`].

use crate::Step;

/// Said when the failure is none of the ones this lane knows.
pub const UNFORESEEN: &str = "That did not work.";

/// What the shell answers with, inside, when an add went into the note but the file does not hold it (matches_disk is
/// not true). It is only ever matched here.
pub const NOT_SAVED: &str = "the line is in the note but not on disk";

/// The sentence for a step that failed with `raw`, the detail the app, the machine or the shell gave.
pub fn plain(step: &Step, raw: &str) -> String {
    let r = raw.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
    let app = || {
        let name = step.args["name"].as_str().unwrap_or(step.app);
        crate::lane::app_label(name)
    };
    if r.contains(NOT_SAVED) && (step.app, step.action) == ("notes", "new_note") {
        let title = step.args["title"].as_str().unwrap_or("that note");
        return format!("I could not save {title}. It is open in Notes, not yet on the disk.");
    }
    if r.contains(NOT_SAVED) {
        return "It is in the note, but could not be saved.".into();
    }
    if has(&["approval card is waiting"]) {
        return "Something is waiting for your answer first. Answer it, then say that again.".into();
    }
    if has(&["grant:", "refused", "asks a person first", "not allowed", "needs approval", "approval"]) {
        return "That needs your approval first, so I did not do it.".into();
    }
    if has(&["desktop is not answering", "desktop did not answer"]) {
        return "The desktop did not answer in time.".into();
    }
    match (step.app, step.action) {
        ("shell", "set_brightness") if has(&["no backlight", "brightness.available"]) => "This screen has no brightness to change.".into(),
        ("shell", "set_brightness") => "The brightness did not change.".into(),
        ("shell", "set_volume") if has(&["did not change", "no working sound"]) => "This machine has no working sound to change.".into(),
        ("shell", "set_volume" | "set_mute") if has(&["audio server", "wpctl", "microphone"]) => "The sound system did not answer.".into(),
        ("shell", "set_volume") => "The volume did not change.".into(),
        ("shell", "set_mute") => "The sound did not change.".into(),
        ("shell", "lock") => "The screen did not lock.".into(),
        ("shell", "show_desktop") => "Not every window could be put away.".into(),
        ("shell", "open_app") if has(&["cannot be opened"]) => format!("{} cannot be opened on this machine.", app()),
        ("shell", "open_app") if has(&["did not start"]) => format!("{} did not start.", app()),
        ("shell", "open_app") if has(&["did not come up"]) => format!("{} did not open on the screen.", app()),
        ("shell", "open_app") => format!("{} did not open.", app()),
        ("shell", "set_do_not_disturb") => "Do Not Disturb did not change.".into(),
        ("shell", "set_dark_style") => "The look of the screen did not change.".into(),
        ("notes", "open_note" | "append") if has(&["did not open in time"]) => "Notes did not open in time.".into(),
        ("notes", "open_note") if has(&["no note is called"]) => "There is no note with that name.".into(),
        ("notes", "open_note") => "That note did not open.".into(),
        ("notes", "append") => "The line could not be added.".into(),
        ("notes", "take_back_line") => "That line could not be taken back. The note may have changed since.".into(),
        ("notes", "new_note") => "That note could not be made.".into(),
        ("notes", "take_back_note") => "That note could not be taken back. It may have changed since.".into(),
        ("files", "go") => "Files could not open that folder.".into(),
        ("calendar", "add_event") => "It could not be added to your calendar.".into(),
        ("calendar", "delete_made_event") if r.contains(&crate::confirm::CHANGED_SINCE.to_lowercase()) => crate::confirm::CHANGED_SINCE.into(),
        ("calendar", "delete_made_event") if crate::confirm::is_gone(&r) => crate::confirm::ALREADY_GONE.into(),
        ("calendar", "delete_made_event") => "That event could not be taken back.".into(),
        _ => UNFORESEEN.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn step(app: &'static str, action: &'static str, args: serde_json::Value) -> Step {
        Step { app, action, args }
    }

    #[test]
    fn each_way_to_fail_has_a_sentence_of_its_own() {
        let cases = [
            (step("shell", "set_brightness", json!({"level": 60})), "this machine has no backlight, so there is no brightness to set (`describe shell` shows brightness.available: false)", "This screen has no brightness to change."),
            (step("shell", "set_volume", json!({"level": 30})), "the volume did not change: 30% was asked for and the output stayed at 55%. This machine may have no working sound output", "This machine has no working sound to change."),
            (step("shell", "set_mute", json!({"muted": true})), "wpctl could not be run", "The sound system did not answer."),
            (step("shell", "lock", json!({})), "the desktop did not answer in time", "The desktop did not answer in time."),
            (step("shell", "show_desktop", json!({})), "a window stayed: Terminal", "Not every window could be put away."),
            (step("shell", "open_app", json!({"name": "files"})), "Files cannot be opened on this machine", "Files cannot be opened on this machine."),
            (step("shell", "open_app", json!({"name": "music"})), "Music did not come up on the screen", "Music did not open on the screen."),
            (step("shell", "open_app", json!({"name": "notes"})), "`open_app` was not run: an approval card is waiting for the person at this machine", "Something is waiting for your answer first. Answer it, then say that again."),
            (step("shell", "set_do_not_disturb", json!({"on": true})), "the Do Not Disturb switch did not move", "Do Not Disturb did not change."),
            (step("shell", "set_dark_style", json!({"dark": true})), "the appearance did not change", "The look of the screen did not change."),
            (step("notes", "open_note", json!({"title": "Work"})), "No note is called \"Work\"", "There is no note with that name."),
            (step("notes", "append", json!({"title": "Work"})), "GRANT: update needs a card", "That needs your approval first, so I did not do it."),
            (step("notes", "append", json!({"title": "Work"})), NOT_SAVED, "It is in the note, but could not be saved."),
            (step("notes", "take_back_line", json!({})), "There is nothing exact to take back.", "That line could not be taken back. The note may have changed since."),
            (step("notes", "new_note", json!({"title": "Groceries"})), "The library supports up to 2,000 notes and 32 MiB of text. Nothing was created.", "That note could not be made."),
            (step("notes", "new_note", json!({"title": "Groceries"})), "notes did not open in time", "That note could not be made."),
            (step("notes", "take_back_note", json!({})), "There is nothing exact to take back.", "That note could not be taken back. It may have changed since."),
            (step("files", "go", json!({"name": "Documents"})), "Documents is not a folder here any more", "Files could not open that folder."),
            (step("shell", "set_brightness", json!({"level": 60})), "something nobody foresaw: 127.0.0.1:7460", "The brightness did not change."),
            (step("calendar", "update_event", json!({})), "anything at all", UNFORESEEN),
        ];
        for (s, raw, want) in cases {
            assert_eq!(plain(&s, raw), want, "{raw}");
        }
    }

    #[test]
    fn what_is_said_has_no_code_no_action_name_no_address_and_none_of_the_detail() {
        let raws = [
            "this machine has no backlight (`describe shell` shows brightness.available: false)",
            "`level` is 200; it must be from 0 to 100",
            "127.0.0.1:7460 had a server error (502)",
            "no way to do set_volume here",
            "`on` is missing",
            "GRANT: update_event is graded sensitive",
            "the app did not accept it",
            "wpctl could not be run",
        ];
        for (app, action) in [("shell", "set_volume"), ("shell", "set_mute"), ("shell", "set_brightness"), ("shell", "lock"), ("shell", "show_desktop"), ("shell", "open_app"), ("shell", "set_do_not_disturb"), ("shell", "set_dark_style"), ("notes", "open_note"), ("notes", "append"), ("notes", "take_back_line"), ("notes", "new_note"), ("notes", "take_back_note"), ("files", "go"), ("x", "y")] {
            for raw in raws {
                let said = plain(&step(app, action, json!({"name": "notes"})), raw);
                for bad in ['`', '_', ':', '{', '('] {
                    assert!(!said.contains(bad), "{said:?} for {action} / {raw}");
                }
                assert!(!said.contains("127") && !said.contains("describe") && !said.contains("GRANT") && !said.contains("set_"), "{said}");
                assert!(said.ends_with('.'), "{said}");
            }
        }
    }
}
