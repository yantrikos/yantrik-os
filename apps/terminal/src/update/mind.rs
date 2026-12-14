//! What a Mind may do through Terminal (#1124, H1).
//!
//! A Mind acts only in a Terminal window of its own (`terminal#N`, #1742): the bridge sends all of
//! its Terminal acts there, `new_tab` and `open_directory` opening the window first (a plain `terminal` `run` is the agent's own terminal; `run` on `terminal#N` runs in the window). The
//! person's window, and a caller with no agent identity (owner 0), are refused in `apply`.
//!
//! The person's own shell sees the workshops root and has `sudo`; a Mind's input must never reach
//! it. A Mind's `new_tab` and `open_directory` start a shell in the outside view (`outside.rs`),
//! and its `run` and `send_input` go only to a tab that was started that way. Into any other tab
//! they are refused, in a sentence that says what to do. The command's text is never read: a `cd`
//! in the same line, or a directory that changes after a check, defeats any such match, and the
//! view makes it unnecessary.

use yantrik_app::effects::Effects;

use super::{panes, refuse, surface, tabs};
use crate::command::{Command, Why};
use crate::model::Model;
use crate::owner::Owner;
use crate::Terminal;

type Fx = Effects<Terminal>;

/// The sentence for input aimed at a shell the Mind did not open.
pub const NOT_YOURS: &str = "This tab is the person's own shell, which a Mind does not type into. \
    `new_tab` starts one of your own (a shell that cannot see Minds' workshops, has no sudo and cannot call `yos`), \
    and `run` and `send_input` go to it once it is the active tab. Nothing was sent.";

/// The sentence for input aimed at a shell another Mind opened.
pub const NOT_THE_SAME_MIND: &str = "This tab was opened by another Mind, whose keys and screen are its own. \
    `new_tab` starts one of yours. Nothing was sent.";

/// Is the active tab one `owner` opened, in the outside view?
pub fn active_is_theirs(m: &Model, owner: Owner) -> bool {
    m.tab().is_some_and(|t| t.outside && t.owner == Some(owner))
}

pub fn apply(m: &mut Model, fx: &mut Fx, owner: Owner, command: Command) {
    // A Mind acts only on the window it opened: never the person's, never another Mind's (#1742).
    if let Err(sentence) = m.window.admits(owner) {
        return refuse(m, fx, sentence);
    }
    // An unknown program (a harness call with no agent token, or a Mind account with none) is
    // nobody's: it may not write to any pty, in any mode (#1685).
    if owner == 0 && matches!(command, Command::Run(_) | Command::SendInput(_)) {
        return refuse(m, fx, crate::owner::UNKNOWN_PROGRAM);
    }
    match command {
        // Its own pane in the tab in front is where its input goes, wherever the person's keyboard is.
        Command::Run(line) if panes::mind_target(m, owner).is_some() => {
            let at = panes::mind_target(m, owner).unwrap_or(m.active);
            surface::run_at(m, fx, line, at, Some(owner))
        }
        Command::SendInput(text) if panes::mind_target(m, owner).is_some() => {
            let at = panes::mind_target(m, owner).unwrap_or(m.active);
            surface::send_input_at(m, fx, text, at, Some(owner))
        }
        Command::Run(_) | Command::SendInput(_) if m.tab().is_some_and(|t| t.outside && t.owner != Some(owner)) => refuse(m, fx, NOT_THE_SAME_MIND),
        Command::Run(_) | Command::SendInput(_) if m.tab().is_some() && !active_is_theirs(m, owner) => refuse(m, fx, NOT_YOURS),
        Command::Run(line) => surface::run(m, fx, line, Some(owner)),
        Command::SendInput(text) => surface::send_input(m, fx, text, Some(owner)),
        Command::NewTab => tabs::new_tab(m, fx, Why::NewTab, Some(owner)),
        Command::OpenDirectory(given) => surface::open_directory(m, fx, given, Some(owner)),
        // A pane beside the person's is the Mind's own; it never closes one and never types into
        // one of the person's. "Type in all panes" is not a command a Mind has at all.
        Command::SetLayout { tab, panes: n } => panes::set_layout(m, fx, tab, n, Some(owner)),
        Command::SplitPane(how) => panes::split(m, fx, how, Some(owner)),
        Command::SetSeeThrough(percent) => crate::see_through::set(m, fx, percent),
        Command::FocusPane(index) => panes::focus_at(m, fx, index, Some(owner)),
        _ => refuse(m, fx, "That is not something a Mind asks Terminal for."),
    }
}
