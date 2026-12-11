//! The note as a page (#1650): ticking a task on it, the one change the page makes.

use yantrik_app::intents::Intents;
use yantrik_ipc_contracts::action_kind::ActionKind;

use super::{act, add, arg, refuse};
use crate::command::Act;
use crate::Notes;

pub(super) fn table(table: &mut Intents<Notes>) {
    add(
        table,
        // Graded as `set_content` is: it changes the note's text, and the person's page shows it.
        act(
            "tick",
            "Tick, or untick, the task on one line of the note that is open — a Markdown task, \
             `- [ ]` or `- [x]` — and save it. Only that box changes; `undo` takes it back. A line \
             that is not a task is refused and nothing changes.",
        ).kind(ActionKind::Change)
        .risk("sensitive")
        .arg(arg(
            "line",
            "The line of the note's text the task is on, counting the first line as 1, as the \
             `content` in `describe` shows it.",
        )),
        |a| {
            let line = a
                .raw()
                .get("line")
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
                .filter(|n| *n > 0);
            match line {
                Some(line) => Ok(Act::Tick { line: line as usize }),
                None => Err(refuse("`tick` needs `line`: the number of the line the task is on, 1 for the first.".into())),
            }
        },
    );
}
