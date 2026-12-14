//! Whose Terminal window this is (#1742, section 3).
//!
//! A person's Terminal is `terminal`. A Mind that opens the Terminal gets a window of its own: a
//! second process, started by the shell with `YANTRIK_TERMINAL_INSTANCE=<n>` and the token of the
//! Mind it is for, answering as `terminal#<n>`. It never focuses, takes over or adds a tab to the
//! person's window, and a Mind's `act` goes only to the window it opened.
//!
//! The window is the Mind's own wherever it is drawn: in Mind View too, where it is a copy the
//! person watches read-only (`for_mind`), and its own Mind acts in it all the same.
//!
//! The token is read once, at start, from a file the shell left and removed; only a hash of it is
//! kept (`owner.rs`), as for every Mind's tab.

use crate::owner::Owner;

/// The file the shell writes into the window's own state folder before it starts it:
/// `{"instance": 2, "token": "<the Mind's agent token>"}`. Read once and removed, so the token is
/// kept nowhere; only a hash of it is held (`owner.rs`).
pub const FILE: &str = "window.json";

/// What a Mind is told when it acts on the person's own Terminal window.
pub const PERSONS_WINDOW: &str = "This is the person's own Terminal window, and a Mind does not act on it: it never adds a tab, \
    a pane or a command to it. With your agent token (os_act through the MCP bridge) every Terminal act goes to a window of your own \
    (`terminal#N`, which `new_tab` and `open_directory` open for you); `open_app terminal` starts one too and names it. A plain `terminal` `run` stays your own terminal, and `run` on `terminal#N` runs in that window. \
    A caller with no agent identity (owner 0, such as the in-process companion) has no window of its own and is refused here. \
    Nothing was done.";

/// What a Mind is told when it acts on a Terminal window another Mind opened.
pub const ANOTHER_MINDS_WINDOW: &str = "This Terminal window was opened by another Mind, which alone acts on it. \
    `open_app terminal` starts one of your own. Nothing was done.";

/// Whose window this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// The person's: instance 1, the one the dock focuses.
    Person,
    /// A window opened for one Mind: its number (2 and up) and the Mind.
    Mind { instance: u32, owner: Owner },
    /// Any caller may act (tests of what a Mind does inside a window), asked for by a file that
    /// says `{"test_open": true}`; never what a missing file means.
    #[cfg(test)]
    Open,
}

impl Window {
    /// Read what the shell left for this window, and remove it, whatever it holds and whether or
    /// not this is a Mind's copy for Mind View (a Mind's own window runs there by default). No
    /// file, a file that does not parse, or a file that is not this profile's own is the person's
    /// window: nothing is guessed into a Mind's. Under test a missing file is the person's too;
    /// a test that needs a Mind's window writes the file.
    pub fn read(paths: &yantrik_app::Paths) -> Window {
        let file = paths.state_dir().join(FILE);
        let text = std::fs::read_to_string(&file);
        let _ = std::fs::remove_file(&file);
        match text {
            Ok(text) => match Window::parse(&text) {
                // Only a window started as `i<N>` honours a file that says it is window N: a file
                // left in the person's profile, or in another's, is nobody's.
                Window::Mind { instance, owner } if paths.profile() == format!("i{instance}") => Window::Mind { instance, owner },
                #[cfg(test)]
                Window::Open => Window::Open,
                _ => Window::Person,
            },
            Err(_) => Window::Person,
        }
    }

    /// The file's text. Anything that is not a number from 2 up with a token is the person's
    /// window: nothing is guessed into a Mind's.
    pub fn parse(text: &str) -> Window {
        let json: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        #[cfg(test)]
        if json["test_open"].as_bool() == Some(true) {
            return Window::Open;
        }
        let instance = json["instance"].as_u64().and_then(|n| u32::try_from(n).ok());
        Window::of(instance, json["token"].as_str())
    }

    /// [`Window::parse`] from the two values, so the rule has a test.
    pub fn of(instance: Option<u32>, token: Option<&str>) -> Window {
        match (instance.filter(|n| (2..=9999).contains(n)), token.map(str::trim).filter(|t| !t.is_empty())) {
            (Some(instance), Some(token)) => Window::Mind { instance, owner: crate::owner::of_token(token) },
            _ => Window::Person,
        }
    }

    /// The Mind this window is for.
    pub fn owner(self) -> Option<Owner> {
        match self {
            Window::Mind { owner, .. } => Some(owner),
            _ => None,
        }
    }

    /// The name `yos ls` and `describe` know it by: `terminal` for the person's, `terminal#N`.
    pub fn name(self) -> String {
        match self {
            Window::Mind { instance, .. } => format!("terminal#{instance}"),
            _ => "terminal".to_string(),
        }
    }

    /// Whether `caller`, a Mind, may act on this window. The person's own calls never come here.
    pub fn admits(self, caller: Owner) -> Result<(), &'static str> {
        match self {
            Window::Person => Err(PERSONS_WINDOW),
            Window::Mind { owner, .. } if owner == caller && caller != 0 => Ok(()),
            Window::Mind { .. } => Err(ANOTHER_MINDS_WINDOW),
            #[cfg(test)]
            Window::Open => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_a_minds_only_with_a_number_from_two_and_a_token() {
        assert_eq!(Window::of(None, None), Window::Person);
        assert_eq!(Window::of(Some(2), None), Window::Person, "a number alone names no Mind");
        assert_eq!(Window::of(None, Some("tok")), Window::Person, "a token alone names no window");
        assert_eq!(Window::of(Some(1), Some("tok")), Window::Person, "1 is the person's");
        assert_eq!(Window::of(Some(3), Some("  ")), Window::Person);
        assert_eq!(Window::parse("not json"), Window::Person);
        assert_eq!(Window::parse(r#"{"instance":"3","token":"t"}"#), Window::Person, "a number is a number");
        assert_eq!(Window::parse(r#"{"instance":1}"#), Window::Person);
        let w = Window::parse(r#"{"instance":3,"token":"tok-a"}"#);
        assert_eq!(w, Window::Mind { instance: 3, owner: crate::owner::of_token("tok-a") });
        assert_eq!(w.name(), "terminal#3");
        assert_eq!(Window::Person.name(), "terminal");
    }

    /// The shell leaves the file where this reads it, without the framework's `Paths`
    /// (`crates/yantrik-ui/src/terminal_windows.rs`, `window_file`): the layout it relies on.
    #[test]
    fn the_file_is_where_the_shell_leaves_it() {
        let root = std::path::Path::new("/run/user/1000/yantrik-mind-terminals/2");
        let paths = yantrik_app::Paths::under(root, "terminal", "i2");
        assert_eq!(paths.state_dir().join(FILE), root.join("state").join("yantrik").join("terminal").join("window.json"));
        assert_eq!(paths.instance_name(), "terminal.i2", "and the socket is app-terminal.i2.sock, which `yos` calls terminal#2");
    }

    #[test]
    fn a_mind_is_admitted_to_its_own_window_and_to_no_other() {
        let a = crate::owner::of_token("tok-a");
        let b = crate::owner::of_token("tok-b");
        let mine = Window::Mind { instance: 2, owner: a };
        assert_eq!(mine.admits(a), Ok(()));
        assert_eq!(mine.admits(b), Err(ANOTHER_MINDS_WINDOW));
        assert_eq!(mine.admits(0), Err(ANOTHER_MINDS_WINDOW), "an unknown program is nobody's");
        assert_eq!(Window::Person.admits(a), Err(PERSONS_WINDOW), "never the person's");
        assert_eq!(Window::Person.admits(0), Err(PERSONS_WINDOW));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-window-read-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn leave_file(paths: &yantrik_app::Paths, text: &str) -> std::path::PathBuf {
        std::fs::create_dir_all(paths.state_dir()).unwrap();
        let file = paths.state_dir().join(FILE);
        std::fs::write(&file, text).unwrap();
        file
    }

    #[test]
    fn no_file_and_a_file_that_does_not_parse_are_the_persons_window() {
        let dir = scratch("none");
        let paths = yantrik_app::Paths::under(&dir, "terminal", "i2");
        assert_eq!(Window::read(&paths), Window::Person, "no file, even under test");
        let file = leave_file(&paths, "{ not json");
        assert_eq!(Window::read(&paths), Window::Person, "a malformed file");
        assert!(!file.exists(), "and it is removed all the same");
        let file = leave_file(&paths, "");
        assert_eq!(Window::read(&paths), Window::Person);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_is_honoured_only_in_the_profile_it_names() {
        let dir = scratch("profile");
        let text = r#"{"instance":2,"token":"tok-a"}"#;
        let own = yantrik_app::Paths::under(&dir, "terminal", "i2");
        let file = leave_file(&own, text);
        assert_eq!(Window::read(&own), Window::Mind { instance: 2, owner: crate::owner::of_token("tok-a") });
        assert!(!file.exists(), "read once and removed");
        for profile in ["default", "i3", "i22", "work"] {
            let other = yantrik_app::Paths::under(&dir, "terminal", profile);
            let file = leave_file(&other, text);
            assert_eq!(Window::read(&other), Window::Person, "{profile}: the file is not its own");
            assert!(!file.exists(), "{profile}: and it is deleted, token and all");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
