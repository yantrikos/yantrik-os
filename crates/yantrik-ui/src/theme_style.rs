//! What `describe shell` says of Dark and Light beside the looks (#2153).
//!
//! Six looks are dark and two are light, and a mind that read only the one in use concluded that
//! there is nothing to turn on. Light and dark each keep the look used last, and this says which
//! is on now.

use serde_json::{json, Value};

/// The reading: which of Dark and Light is on, that both are there, and the act that changes it.
pub fn reading(dark_on: bool) -> Value {
    let on = if dark_on { "dark" } else { "light" };
    json!({
        "on": on,
        "choices": ["dark", "light"],
        "change_with": "shell.set_dark_style",
        "note": format!(
            "{} is on now. Each of the two brings back the look used last of its kind. To switch, use `shell.set_dark_style` with \
             `dark` true or false, or `automatic` true (the person's grade applies), or show the person where: Settings, Appearance.",
            if dark_on { "Dark" } else { "Light" }
        ),
    })
}

/// The guide's places for the two choices: Settings' Dark (2) and Light (3).
const DARK: i32 = 2;
const LIGHT: i32 = 3;

/// What the guide says instead of "choose Dark to switch", when the place asked for is the one
/// already on: where the choice is, and no "Do it" to press (nothing would change).
pub fn already(target: i32, dark_on: bool) -> Option<&'static str> {
    match (target, dark_on) {
        (DARK, true) => Some("Dark mode is on already. This is where you change it."),
        (LIGHT, false) => Some("Light mode is on already. This is where you change it."),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_which_is_on_and_that_both_are_there() {
        for (dark, on) in [(true, "dark"), (false, "light")] {
            let r = reading(dark);
            assert_eq!(r["on"], on);
            assert_eq!(r["choices"], json!(["dark", "light"]));
            let note = r["note"].as_str().unwrap();
            assert!(note.starts_with(&format!("{} is on now", if dark { "Dark" } else { "Light" })), "{note}");
            assert!(note.contains("automatic"), "{note}");
        }
    }

    #[test]
    fn it_names_the_act_that_changes_it_and_the_act_exists() {
        let r = reading(true);
        assert_eq!(r["change_with"], "shell.set_dark_style");
        assert!(include_str!("control_theme.rs").contains("\"set_dark_style\""), "the act this names is registered");
        assert!(r["note"].as_str().unwrap().contains("shell.set_dark_style"));
    }

    #[test]
    fn dark_asked_for_while_dark_is_on_says_so_and_offers_nothing_to_press() {
        assert_eq!(already(DARK, true), Some("Dark mode is on already. This is where you change it."));
        assert_eq!(already(LIGHT, false), Some("Light mode is on already. This is where you change it."));
    }

    #[test]
    fn the_other_choice_and_other_places_keep_the_guide_as_it_was() {
        assert_eq!(already(DARK, false), None, "Dark is off: choosing it changes something");
        assert_eq!(already(LIGHT, true), None);
        for other in [0, 1, 4, 5, 6, 7, 11, 31] {
            assert_eq!(already(other, true), None);
            assert_eq!(already(other, false), None);
        }
    }
}
