//! The four actions a mind has: what they check, what they send to the shell, and what they are
//! told. A refusal is said twice: to the caller, and on the notice line the person sees.
//!
//! The input is queued for the shell here, on the UI thread, in the order it was asked for: that
//! is a bounded channel and a one-byte wake-up, and the session's own worker is what writes the
//! PTY. What the shell does with it is waited for on a worker (`wait.rs`) and told in the answer.

use std::path::PathBuf;

use yantrik_app::effects::Effects;

use super::{frame, refuse, tabs};
use crate::command::{Command, Why};
use crate::model::{tabs_full, Model};
use crate::owner::Owner;
use crate::wait::{self, Sent, WAIT};
use crate::Terminal;

type Fx = Effects<Terminal>;

const NO_SHELL: &str = "No shell is open in this Terminal; `new_tab` starts one.";

fn busy_with(why: &crate::session::Blocked) -> String {
    let program = match why {
        crate::session::Blocked::Program(p) => p.as_str(),
        crate::session::Blocked::Unreadable => return "This tab has a job in front, and a program whose name could not be read is in front, so it is not known to take typed input. Only the person's own keyboard types there. Open a tab of your own in your Terminal window with `new_tab`. Nothing was sent.".into(),
    };
    format!("This tab is running {program}, an interactive program that acts on what is typed to it (another agent's session, or a full-screen program). Only the person's own keyboard types there. Run it with `agent_run`, or open a tab of your own in your Terminal window with `new_tab`. Nothing was sent.")
}

/// A Mind's own tab (one it opened, in the outside view) is its to type into whatever runs there:
/// rule 3 guards the person's tabs and other owners' tabs, not the caller's own.
fn is_callers_own(tab: &crate::model::Tab, caller: Option<Owner>) -> bool {
    caller.is_some_and(|owner| tab.outside && tab.owner == Some(owner))
}

const HALF_TYPING: &str = "The person is typing a line in this shell; `run` ends their line with its Return. Wait for their line to finish, or start your own tab with `new_tab`.";

pub fn run(m: &mut Model, fx: &mut Fx, command: String, caller: Option<Owner>) {
    run_at(m, fx, command, m.active, caller);
}

/// `run` in the shell at `at` (an index into the tabs): the one in front, or a Mind's own pane.
pub fn run_at(m: &mut Model, fx: &mut Fx, command: String, at: usize, caller: Option<Owner>) {
    let command = command.trim().to_string();
    if command.is_empty() {
        return refuse(m, fx, "`run` needs `command`: one command line for the active shell.");
    }
    let Some(tab) = m.tabs.get(at) else {
        return refuse(m, fx, NO_SHELL);
    };
    if !tab.session.alive() {
        return refuse(m, fx, "The shell in this tab has exited; `new_tab` starts another.");
    }
    if let Some(why) = tab.session.takes_no_typed_input().filter(|_| !is_callers_own(tab, caller)) {
        return refuse(m, fx, busy_with(&why));
    }
    // A line under the cursor is the person's only while the shell is at its prompt: with a job in
    // front that text belongs to the program, and a view scrolled back to read what ran says
    // nothing at all about the line the shell is holding.
    let snap = tab.session.snapshot();
    let row = snap.text.split('\n').nth(usize::from(snap.cursor.0)).unwrap_or("");
    if snap.scrollback == 0 && !tab.session.job_in_front() && typing(row, snap.cursor.1) {
        return refuse(m, fx, HALF_TYPING);
    }
    let (id, session) = (tab.id, tab.session.clone());
    let before = session.revision();
    let screen = snap.text;
    session.set_scrollback(0);
    if let Err(e) = session.write(format!("{command}\r").as_bytes()) {
        return refuse(m, fx, e);
    }
    frame::mark_due_at(m, fx, at);
    fx.spawn_or(Command::AnswerLost, move |_| wait::answer(session, id, before, Sent::Line { command, screen }, WAIT));
}

/// Whether the row the cursor is on carries a line of the person's: two characters of theirs
/// under the cursor, with no space between them and the cursor.
///
/// The cursor sits in the cell after the last thing drawn — at `yantrik $ ` it is past the end of
/// the row — so what tells an open prompt from a line being typed is what is before the cursor,
/// not where the cursor ends against the row. A prompt whose owner left off the trailing space
/// ends in one glyph (`$`, `#`, `❯`), which is why two are asked for: a line of one character
/// goes unseen, and letting it run is kinder than landing on the person's keystrokes.
fn typing(row: &str, cursor: u16) -> bool {
    let before = row.chars().take(usize::from(cursor)).collect::<Vec<char>>();
    before.len() > 1 && before.iter().rev().take(2).all(|c| !c.is_whitespace())
}

pub fn send_input(m: &mut Model, fx: &mut Fx, text: String, caller: Option<Owner>) {
    send_input_at(m, fx, text, m.active, caller);
}

pub fn send_input_at(m: &mut Model, fx: &mut Fx, text: String, at: usize, caller: Option<Owner>) {
    if text.is_empty() {
        return refuse(m, fx, "`send_input` needs `text`: the exact characters to send to the shell.");
    }
    let Some(tab) = m.tabs.get(at) else {
        return refuse(m, fx, NO_SHELL);
    };
    if let Some(why) = tab.session.takes_no_typed_input().filter(|_| !is_callers_own(tab, caller)) {
        return refuse(m, fx, busy_with(&why));
    }
    // What was running is the last probe's word, a tenth of a second old at most while a job runs.
    let (id, session, was_running) = (tab.id, tab.session.clone(), tab.facts.running.clone());
    let before = session.revision();
    if let Err(e) = session.write(text.as_bytes()) {
        return refuse(m, fx, e);
    }
    frame::mark_due_at(m, fx, at);
    let count = text.len();
    fx.spawn_or(Command::AnswerLost, move |_| {
        wait::answer(session, id, before, Sent::Bytes { count, was_running }, WAIT)
    });
}

pub fn open_directory(m: &mut Model, fx: &mut Fx, given: String, owner: Option<crate::owner::Owner>) {
    let given = given.trim().to_string();
    if given.is_empty() {
        return refuse(m, fx, "`open_directory` needs `directory`: an absolute path to a folder.");
    }
    let dir = PathBuf::from(&given);
    if !dir.is_absolute() {
        return refuse(m, fx, format!("`directory` has to be an absolute path; `{given}` is not one."));
    }
    // A Mind's workshop is not a place a shell opens in, for anyone (#1124, H1): a Mind's shell
    // would start in a view where it does not exist.
    if let Err(why) = yantrik_ipc_contracts::home_paths::workshops::refuse(&given) {
        return refuse(m, fx, why);
    }
    if let Some(full) = tabs_full(m.tabs.len() + m.spawning + m.reserved()) {
        return refuse(m, fx, full);
    }
    tabs::start(m, fx, Why::Directory(given), Some(dir), owner);
}

/// A worker that waited for a shell never answered: a panic, or the pool at its bound.
pub fn lost(m: &mut Model, fx: &mut Fx) {
    refuse(m, fx, "Terminal did not answer. The input may have been sent; look at `describe` before trying again.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_not_a_line_and_a_line_is_not_a_prompt() {
        assert!(!typing("yantrik $ ", 10), "the cursor sits past an empty prompt");
        assert!(!typing("yantrik $", 9), "nor past a prompt written without its trailing space");
        assert!(!typing("", 0), "nor past a row nothing is on");
        assert!(typing("yantrik $ cd", 12));
        assert!(!typing("yantrik $ l", 11), "one character of theirs reads as the prompt's own glyph");
    }
}
