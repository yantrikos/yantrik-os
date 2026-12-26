//! The person's own folders, for the direct lane's "show my downloads" (#1989): which top folders of home Files may be opened at,
//! and the one path a name comes to. Reads the disk; decides nothing else.

use std::path::PathBuf;

/// The folders at the top of the home: real folders (not links), not hidden. Whole or `None`.
pub fn top_folders() -> Option<Vec<String>> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    // The crate's own reading, where a home with no folders is an empty list and not a failure (tested there).
    yantrik_say::library::folders_in(&home)
}

/// The path of the folder `name` at the top of the home, checked again now: a plain name, not hidden, a real folder and not a link.
pub fn path_of(name: &str) -> Result<String, String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return Err("that is not one of your folders".to_string());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("there is no home folder")?;
    let path = home.join(name);
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
        return Err(format!("{name} is not a folder here any more"));
    }
    Ok(path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    /// #1989 round 2: the facts about the mind are asked once (`ai_status::mind_now`), by the reply and by the composer's line, and the
    /// chooser's button is not offered where screen 2 is the disk installer; the folders are read by the crate, where a home with
    /// none is an empty list.
    #[test]
    fn the_mind_is_asked_once_the_chooser_is_not_the_installer_and_folders_are_the_crates() {
        let chat = include_str!("wire/chat.rs");
        let card = include_str!("wire/runs_on_card.rs");
        assert!(chat.contains("super::ai_status::mind_now()") && card.contains("super::ai_status::mind_now()"));
        assert!(!chat.contains("Mind::from_fact") && !card.contains("Mind::from_fact"), "no second way of knowing");
        let now = include_str!("wire/ai_status.rs").split_once("fn mind_now(").unwrap().1.split_once("\n}\n").unwrap().0;
        assert!(now.contains("active_id() == super::harness::BUILTIN_ID") && now.contains("companion::is_stopped()"));
        assert!(chat.contains("button_offered(live)") && chat.contains("get_onboard_installer_mode()"));
        assert!(include_str!("wire/onboarding.rs").split_once("pub fn open_chooser(").unwrap().1.contains("button_offered(ui.get_onboard_installer_mode())"));
        assert!(include_str!("say_folders.rs").contains("yantrik_say::library::folders_in(&home)"));
    }
}
