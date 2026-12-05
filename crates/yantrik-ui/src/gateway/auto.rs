//! Which minds the person asked to have a spent day switched past by itself (#1532, "Do this
//! automatically next time"). One setting per mind, kept in `~/.config/yantrik/gateway/auto-switch.json`
//! (names of minds only, no key). Never written for a switch the gateway would not make by itself:
//! the card refuses that choice ([`yantrik_gateway::cards::Cards::choose`]), so a cross-privacy
//! switch is asked each time whatever is stored here.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;

static ON: Mutex<Option<BTreeSet<String>>> = Mutex::new(None);

fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/gateway/auto-switch.json")
}

fn load() -> BTreeSet<String> {
    #[cfg(test)]
    return BTreeSet::new();
    #[cfg(not(test))]
    std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Whether `mind`'s person asked for automatic switches.
pub(crate) fn is_on(mind: &str) -> bool {
    let mut on = ON.lock().unwrap_or_else(|e| e.into_inner());
    on.get_or_insert_with(load).contains(mind)
}

/// Turn it on or off for `mind`, and keep it across a restart.
pub(crate) fn set(mind: &str, on_now: bool) {
    let mut on = ON.lock().unwrap_or_else(|e| e.into_inner());
    let minds = on.get_or_insert_with(load);
    if on_now { minds.insert(mind.to_string()) } else { minds.remove(mind) };
    #[cfg(not(test))]
    if let Ok(text) = serde_json::to_string(&minds) {
        if let Err(why) = crate::private_file::write(&path(), format!("{text}\n").as_bytes(), crate::private_file::Publish::Replace, || Ok(())) {
            tracing::warn!(error = %why, "the automatic-switch setting was not saved");
        }
    }
}

/// The minds listed in Settings, `(id, name, on)`.
pub(crate) fn rows(minds: &[(String, String)]) -> Vec<(String, String, bool)> {
    minds.iter().map(|(id, name)| (id.clone(), name.clone(), is_on(id))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_lists_each_mind_with_its_switch_and_a_toggle_turns_it_off_again() {
        let minds = vec![("hermes-row-mind".to_string(), "Hermes".to_string()), ("pi-row-mind".to_string(), "Pi".to_string())];
        set("hermes-row-mind", true);
        assert_eq!(rows(&minds), [("hermes-row-mind".into(), "Hermes".into(), true), ("pi-row-mind".into(), "Pi".into(), false)]);
        set("hermes-row-mind", false);
        assert!(rows(&minds).iter().all(|r| !r.2), "off again: asked each time");
    }

    #[test]
    fn it_is_per_mind_and_can_be_turned_off_again() {
        assert!(!is_on("hermes-test-mind"));
        set("hermes-test-mind", true);
        assert!(is_on("hermes-test-mind"));
        assert!(!is_on("pi-test-mind"), "another mind is not switched");
        set("hermes-test-mind", false);
        assert!(!is_on("hermes-test-mind"));
    }
}
