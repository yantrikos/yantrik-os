//! What a recipe's run has read and taken in, kept with the run (#2049, web 3a).
//!
//! A hand-over copies the sender's marks to the agent it hands work to, and the agent's marks come back to the run before the next
//! agent's first word. The shell keeps them in memory, and a run goes on after the shell restarts: the next step then took the saved
//! answer with no marks. So the run keeps them too, in its own variables ([`MARKS_VAR`], one record per run, never per recipe: a
//! recipe run again is a run of its own and hears nothing of the one before), by **name only**: no text of anything read is kept.
//! A saved run that has no such field was saved before the field was kept, and is read as marked (fail closed).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Where a run keeps its marks, in its variables.
pub const MARKS_VAR: &str = "_marks";

/// The name a run read as marked has, when it was saved with no record of what its agents read.
pub const EARLIER_RUN: &str = "an earlier run";

/// A mark is a name, never a paragraph, and a run's marks are a handful at most.
const NAME_CHARS: usize = 80;
const KEPT: usize = 64;

/// What a run has read of the person's own state (`read`), and taken in from outside (`outside`), by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunMarks {
    #[serde(default)]
    pub read: Vec<String>,
    #[serde(default)]
    pub outside: Vec<String>,
}

fn add_to(list: &mut Vec<String>, name: &str) {
    let name: String = name.trim().chars().take(NAME_CHARS).collect();
    if !name.is_empty() && !list.contains(&name) && list.len() < KEPT {
        list.push(name);
    }
}

impl RunMarks {
    /// A run saved with no record of its marks: read as having read, and taken in, something.
    pub fn unknown() -> Self {
        RunMarks { read: vec![EARLIER_RUN.into()], outside: vec![EARLIER_RUN.into()] }
    }

    pub fn is_empty(&self) -> bool {
        self.read.is_empty() && self.outside.is_empty()
    }

    /// Everything `more` holds, added to what this holds. Never takes anything away.
    pub fn add_all(&mut self, more: &RunMarks) {
        more.read.iter().for_each(|n| add_to(&mut self.read, n));
        more.outside.iter().for_each(|n| add_to(&mut self.outside, n));
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// The marks a run has, from its saved variable (`saved`) and whether agents have run in it (`agents_ran`: its `_agents` is there). A
/// run that has had no agent has read nothing through one; a run that has, and has no record, or one that does not read, is marked.
pub fn read_saved(saved: Option<&Value>, agents_ran: bool) -> RunMarks {
    match saved {
        Some(value) => serde_json::from_value(value.clone()).unwrap_or_else(|_| RunMarks::unknown()),
        None if agents_ran => RunMarks::unknown(),
        None => RunMarks::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(read: &[&str], outside: &[&str]) -> RunMarks {
        RunMarks { read: read.iter().map(|s| s.to_string()).collect(), outside: outside.iter().map(|s| s.to_string()).collect() }
    }

    /// A run saved and read back holds the same names, in both lists.
    #[test]
    fn a_run_saved_and_read_back_holds_the_same_marks() {
        let held = marks(&["email.search", "os_describe"], &["email.search"]);
        let saved = held.to_value();
        assert_eq!(read_saved(Some(&saved), true), held);
        assert_eq!(read_saved(Some(&saved), false), held);
        assert!(saved.to_string().len() < 200, "names only: {saved}");
    }

    /// A saved run without the field is read as marked once agents have run in it; one with no agent has read nothing through one.
    #[test]
    fn a_saved_run_without_the_field_is_read_as_marked() {
        let got = read_saved(None, true);
        assert_eq!(got, RunMarks::unknown());
        assert!(!got.is_empty() && got.read == [EARLIER_RUN] && got.outside == [EARLIER_RUN], "{got:?}");
        assert!(read_saved(None, false).is_empty(), "a run no agent has run in has nothing");
        assert_eq!(read_saved(Some(&serde_json::json!("not marks")), false), RunMarks::unknown(), "one that does not read is marked too");
    }

    /// Two runs of one recipe each hold their own: adding to one adds nothing to the other, and a name is short.
    #[test]
    fn marks_add_and_never_take_away_and_are_bounded() {
        let (mut first, second) = (marks(&["a"], &[]), RunMarks::default());
        first.add_all(&marks(&["b"], &["b"]));
        assert_eq!((first.read.len(), first.outside.len()), (2, 1));
        assert!(second.is_empty());
        first.add_all(&marks(&[&"x".repeat(500)], &[]));
        assert!(first.read.iter().all(|n| n.chars().count() <= NAME_CHARS), "{first:?}");
        let many: Vec<String> = (0..200).map(|n| format!("m{n}")).collect();
        let mut full = RunMarks::default();
        full.add_all(&RunMarks { read: many, outside: vec![] });
        assert_eq!(full.read.len(), KEPT);
    }
}
