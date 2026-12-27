//! In which chat a thing was made (#2031): the taint scope the person's chat with a mind was in when the shell was told the mind
//! made it, kept beside the thing's id.
//!
//! The Lens chat is always `<mind>:main`; the person's + clears the screen, sends `/new` and begins a new taint scope, and the
//! agent's id stays the same. So "made in this chat" is not the agent's id: it is the scope the caller is in now being the one the
//! make was recorded in (`make_list::own_for`). Kept on disk, so that a restart is not a new chat (the taint scope itself lasts
//! over one); a file that cannot be read is no record, and nothing is then made in this chat: a card.

use std::path::PathBuf;

/// The most things kept; the oldest go first.
const KEPT: usize = 500;

pub struct OwnChats {
    made: Vec<(String, String)>,
    file: Option<PathBuf>,
}

impl OwnChats {
    /// A record that lives only as long as it does (a test).
    pub fn in_memory() -> OwnChats {
        OwnChats { made: Vec::new(), file: None }
    }

    /// The record kept in `file`, read if it is there.
    pub fn kept_in(file: PathBuf) -> OwnChats {
        let made = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        OwnChats { made, file: Some(file) }
    }

    /// The thing `id` was made in the chat whose taint scope is `scope`. Said again, the later word stands. Nothing is kept for
    /// an empty id or scope: a make with no scope known is a thing no correction is unasked for.
    pub fn remember(&mut self, id: &str, scope: &str) {
        if id.is_empty() || scope.is_empty() {
            return;
        }
        self.made.retain(|(thing, _)| thing != id);
        self.made.push((id.to_string(), scope.to_string()));
        let over = self.made.len().saturating_sub(KEPT);
        self.made.drain(..over);
        self.save();
    }

    /// The scope `id` was made in, if the record has it.
    pub fn scope_of(&self, id: &str) -> Option<&str> {
        self.made.iter().find(|(thing, _)| thing == id).map(|(_, scope)| scope.as_str())
    }

    /// Written to a new file and renamed over the old, `0600`, so a crash leaves the record as it was or as it is now.
    fn save(&self) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Some(file) = &self.file else { return };
        let temp = file.with_extension("json.new");
        let written = file.parent().is_none_or(|d| std::fs::create_dir_all(d).is_ok())
            && std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temp).and_then(|mut f| f.write_all(serde_json::to_string(&self.made).unwrap_or_default().as_bytes()).and_then(|()| f.sync_all())).is_ok()
            && std::fs::rename(&temp, file).is_ok();
        if !written {
            let _ = std::fs::remove_file(&temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-own-chats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_thing_is_made_in_the_chat_it_was_recorded_in() {
        let mut chats = OwnChats::in_memory();
        assert_eq!(chats.scope_of("ev-1"), None);
        chats.remember("ev-1", "s-1");
        chats.remember("ev-2", "s-2");
        assert_eq!((chats.scope_of("ev-1"), chats.scope_of("ev-2")), (Some("s-1"), Some("s-2")));
        chats.remember("ev-1", "s-3");
        assert_eq!(chats.scope_of("ev-1"), Some("s-3"), "the later word stands");
        chats.remember("", "s-1");
        chats.remember("ev-3", "");
        assert_eq!((chats.scope_of(""), chats.scope_of("ev-3")), (None, None), "no id or no scope is no record");
    }

    #[test]
    fn the_record_is_bounded_oldest_first() {
        let mut chats = OwnChats::in_memory();
        for i in 0..KEPT + 10 {
            chats.remember(&format!("ev-{i}"), "s-1");
        }
        assert_eq!((chats.scope_of("ev-0"), chats.scope_of("ev-9")), (None, None));
        assert_eq!(chats.scope_of("ev-10"), Some("s-1"));
        assert_eq!(chats.made.len(), KEPT);
    }

    #[test]
    fn the_record_lasts_over_a_restart_privately_and_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = dir("kept");
        let file = dir.join("own-chats.json");
        OwnChats::kept_in(file.clone()).remember("ev-1", "s-1");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!file.with_extension("json.new").exists(), "renamed, not left beside it");
        assert_eq!(OwnChats::kept_in(file.clone()).scope_of("ev-1"), Some("s-1"));
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(OwnChats::kept_in(file).scope_of("ev-1"), None, "an unreadable record is no record");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
