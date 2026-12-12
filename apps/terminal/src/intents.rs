//! What the Mind may ask Terminal by name: the same four actions as before, with the same names,
//! descriptions, parameters and grades, in the same order.
//!
//! Four actions were the best-described of the three apps a mind uses most, and still answered
//! nothing that had been observed: `run` answered `{"accepted": true, "completed": false,
//! "shell_pid": ...}` while the envelope around it said `settled: true`, `send_input` answered
//! `{"accepted": true}`, and `new_tab` answered `{"tabs": n}` whether or not a tab had opened,
//! because the tab cap returned in silence. They answer from what the shell did now (`wait.rs`,
//! `answers.rs`).
//!
//! # Grades
//!
//! Every action is `sensitive` and none is raised: `run` hands a line to the interactive shell the
//! person is looking at, which is the whole of what a terminal is for, and a `dangerous` grade
//! would put it above the shipped `sensitive` ceiling and leave the app publishing nothing a mind
//! could use. What the command itself may destroy is the machine's ceiling to decide
//! (`tool_permission` in settings.yaml), not this app's, and the person can see and interrupt
//! every line that arrives. `run` and `send_input` are open-ended: the line is whatever it is
//! given, a line ending in a newline at the shell's prompt is a command, so each asks once in
//! ask, auto and bypass, and a session rule answers the rest (29 September 2026, 51c4e224).
//! `new_tab` and `open_directory` are not: they start a shell and run nothing they are given.
//! Nothing here opens anything to an agent that was shut to it.
//!
//! A Mind's input never reaches the person's own shell, which sees the workshops root and has
//! `sudo` (#1124, H1): its `new_tab` and `open_directory` start a shell in the outside view, and
//! its `run` and `send_input` go only to such a tab (`update/mind.rs`).
//!
//! # Settling
//!
//! `run` and `send_input` declare that they only start the work, as they always did. Every action
//! is answered when its own command has landed, in the command that carries it.

use std::time::Duration;

use serde_json::Value;
use yantrik_app::control::{Action, Param};
use yantrik_app::intents::{Args, Intent, Intents, Settle};
use yantrik_ipc_contracts::home_paths::workshops;

use crate::command::{Command, Split};
use crate::model::{Model, MAX_TABS};
use crate::Terminal;

/// How long an action may take to land before the Mind is told it did not. A shell is given under
/// a second to answer and a tab a moment to start.
pub const WITHIN: Duration = Duration::from_secs(8);

/// One action, with the one sentence a reader who cannot see the screen needs.
///
/// A description that is only the action's name, or too short to say what it does and to which
/// shell, stops the app before it serves and inside the tests.
fn act(name: &'static str, sentence: impl Into<String>) -> Action {
    let sentence = sentence.into();
    assert!(
        sentence.len() >= 20 && !sentence.starts_with("Terminal:"),
        "terminal action `{name}` was given a placeholder description: {sentence:?}"
    );
    Action::new(name, &sentence)
}

/// One argument, with the format it takes and what leaving it out means. Required by default.
fn arg(name: &'static str, sentence: &'static str) -> Param {
    assert!(sentence.len() >= 15, "terminal argument `{name}` was given no usable description: {sentence:?}");
    Param::text(name).describe(sentence)
}

/// The text of one argument as it was given. A blank one is the update's to refuse, in the
/// sentence the window shows too.
fn text(a: &Args<'_>, name: &str) -> String {
    a.raw().get(name).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub fn table(table: &mut Intents<Terminal>) {
    for (action, parse) in actions() {
        table.add(Intent::new(action, move |a| Ok(from_caller(parse(a)))).settles(Settle::Explicit { within: WITHIN }).reply(answer));
    }
}

/// What an intent answers: what `update` wrote in the command that settled it.
fn answer(m: &Model) -> Value {
    m.answer.clone()
}

type Parse = fn(&Args<'_>) -> Command;

/// A Mind's call is marked as one, so that it only ever reaches a shell in the outside view.
fn from_caller(command: Command) -> Command {
    // A harness call with no token is an unknown program, never the person (#1685): owner 0 names
    // no tab, so it reaches no pty.
    if crate::owner::is_harness_without_token() {
        return Command::FromMind(0, Box::new(command));
    }
    match (yantrik_app::control::agent_is_calling(), crate::owner::of_caller()) {
        // A call with a token is a Mind's; the token names which one.
        (true, owner) => Command::FromMind(owner.unwrap_or(0), Box::new(command)),
        _ => command,
    }
}

/// The declarations, kept apart from the commands so a test can read exactly what a caller is
/// shown.
pub fn actions() -> Vec<(Action, Parse)> {
    vec![
        (
            act(
                "run",
                format!(
                    "Type a command line into the active shell and press Return. It does not wait for \
                 the command to finish: the answer carries what the shell printed in the moment \
                 after, `running` names anything still going, and `describe` shows the rest as it \
                 arrives. There is no exit status \u{2014} ask for one with `; echo exit=$?`. It is for \
                 interactive work: a long command (a render, a build) belongs in `shell.agent_run`. A Mind's \
                 `run` goes only to a tab it opened with `new_tab` or `open_directory`: a shell that \
                 cannot see Minds' workshops, has no sudo and cannot call `yos` (the person's session is not in its view). {} {}",
                    workshops::LOOPBACK_REACH, workshops::STARTUP_REACH
                ),
            )
            .risk("sensitive")
            .defers()
            .open_ended()
            .arg(arg(
                "command",
                "One command line, exactly as it would be typed; a newline is added. It is \
                 interpreted by the shell, so pipes, redirection and `cd` all work, and `cd` moves \
                 this tab for every command after it.",
            )),
            |a| Command::Run(text(a, "command")),
        ),
        (
            act(
                "send_input",
                "Send raw bytes to the active shell without pressing Return \u{2014} for answering a \
                 prompt a running command is waiting on, or sending a control character like \
                 \\u0003 (Ctrl-C) to interrupt it. A Mind's goes only to a tab it opened itself.",
            )
            .risk("sensitive")
            .defers()
            .open_ended()
            .arg(arg(
                "text",
                "The exact characters to send, with no newline added: end it with \\n to submit a \
                 line. \\u0003 interrupts, \\u0004 is end-of-input. Up to 64 KiB.",
            )),
            |a| Command::SendInput(text(a, "text")),
        ),
        (
            act(
                "new_tab",
                format!(
                    "Start another interactive shell in a new tab, in the same directory as the tab \
                     that is active now, and make the new one active. Up to {MAX_TABS} tabs. A Mind's new tab never takes the person's keyboard: its own `run` and `send_input` go there."
                ),
            )
            .risk("sensitive"),
            |_| Command::NewTab,
        ),
        (
            act(
                "open_directory",
                "Start an interactive shell in a new tab whose working directory is this path, make \
                 it active, and bring the Terminal window to the front. A Mind's new tab never takes the person's keyboard: its own `run` and `send_input` go there.",
            )
            .risk("sensitive")
            .arg(arg(
                "directory",
                "An absolute path to an existing folder; symlinks are resolved. It is refused if it \
                 is relative, missing, or not a folder.",
            )),
            |a| Command::OpenDirectory(text(a, "directory")),
        ),
        (
            act(
                "set_layout",
                format!(
                    "Put this many panes in a tab: 1 is the whole window, 2 side by side, 3 one tall pane \
                     and two stacked, 4 two by two, 5 three over two, 6 three by two. More panes keeps the \
                     existing ones and starts fresh shells in the tab's current folder; fewer closes the last \
                     ones, after asking the person if one has a job running (a Mind only adds panes, and \
                     they are its own). Every pane is a session: with all tabs and panes there are at most {MAX_TABS}."
                ),
            )
            .risk("standard")
            .arg(Param::integer("panes").describe("How many panes the tab should have, from 1 to 6."))
            .arg(
                Param::integer("tab")
                    .describe("Which tab, counting from 0 as `describe` lists them. Left out, the tab in front.")
                    .optional(),
            ),
            |a| Command::SetLayout {
                tab: a.raw().get("tab").and_then(Value::as_u64).map(|t| t as usize),
                panes: a.raw().get("panes").and_then(Value::as_u64).unwrap_or(0) as usize,
            },
        ),
        (
            act(
                "set_opacity",
                "Set how much of the Terminal's background stays opaque: 100 is solid, as it always was, and down to 60 the \
                 wallpaper and the windows behind show through the panes. Text, the cursor, the header and the pane \
                 edges stay solid, and a tint of the ground colour stays behind the text so it still reads. It is remembered \
                 with the window's layout, and `describe` reports it as `see_through_percent`.",
            )
            .risk("standard")
            .arg(Param::integer("percent").describe("The percent of the background that stays, from 60 to 100.")),
            |a| Command::SetSeeThrough(a.raw().get("percent").and_then(Value::as_i64)),
        ),
        (
            act(
                "split_pane",
                "Add one pane to the tab in front, with a fresh shell in the same folder (up to 6 panes). The tab is always \
                 one of the six layouts, so the new pane lands where that layout puts it: `describe` lists the panes \
                 in order. A person's split moves the keyboard to the new pane; a Mind's never does, and `focus_pane` \
                 moves the Mind's own `run` there. A Mind's pane carries a gold edge and a name, and the person's \
                 typing in all panes never reaches it.",
            )
            .risk("standard")
            .arg(Param::one_of("direction", &["right", "down"]).describe(
                "right puts the new pane next in the order after the focused pane; down puts it after the end of the focused pane's row or column. Neither promises a side: the six layouts decide where it is drawn.",
            )),
            |a| {
                Command::SplitPane(match a.raw().get("direction").and_then(Value::as_str) {
                    Some("down") => Split::Down,
                    _ => Split::Right,
                })
            },
        ),
        (
            act(
                "focus_pane",
                "Move the keyboard to a pane of the tab in front, so `run` and `send_input` go to it. A Mind can only move \
                 to a pane it opened itself, and for a Mind it moves only where its own `run` goes: the person's keyboard stays put.",
            )
            .risk("standard")
            .arg(Param::integer("pane").describe("Which pane, counting from 0 in the order `describe` lists them.")),
            |a| Command::FocusPane(a.raw().get("pane").and_then(Value::as_u64).map_or(usize::MAX, |p| p as usize)),
        ),
    ]
}
