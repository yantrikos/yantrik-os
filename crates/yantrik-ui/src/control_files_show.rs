//! `files_open` by whole path, for a mind in a turn the person started (#2153).
//!
//! What a mind could only be refused it may now ask the person to see: the same decision as
//! `show_to_person` (`show_turn::place`, then shell-core's `show_file`, which holds the lock,
//! Private mode, the turn the person started and the three shows of a turn), after the checks a
//! path has always had (`here_verdict`, `entry_verdict`: the home, no protected place, no link out
//! of it). The grade of `files_open` is not touched here: in Ask mode the card comes first, as for
//! any other call of it. Anyone else, and any other turn, gets the refusal that was always given.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use yantrik_shell_core::apps::DesktopEntry;
use yantrik_shell_core::show_app::{gate, Situation};
use yantrik_shell_core::show_file::{decide as may_show, FileFacts, Opened};

use crate::control_files_mind as mind;
use crate::control_files_open::Whole;
use crate::mime_dispatch::{classify_with, FileAction, MimeDefaults};

/// A file the shell has decided to show, and what to say of it.
pub(crate) struct Approved {
    pub action: FileAction,
    pub opened: Opened,
    /// The attached mind the show is counted for, if the caller is one.
    pub attached: Option<crate::agents::AgentId>,
}

/// What the file system says of the file at `whole`, or the sentence that says it is not one.
pub(crate) fn facts_of(whole: &Whole) -> Result<FileFacts, String> {
    match std::fs::metadata(&whole.full) {
        Ok(m) if m.is_file() => Ok(FileFacts { regular: true, executable: m.permissions().mode() & 0o111 != 0 }),
        Ok(_) => Err(format!("`{}` in {} is not a file; files_open opens files", whole.name, whole.label)),
        Err(_) => Err(format!("nothing called `{}` in {}", whole.name, whole.label)),
    }
}

/// The pure half: every check, in order, for a caller already placed as a mind in the person's turn.
pub(crate) fn approve(
    whole: &Whole,
    home: &Path,
    installed: &[DesktopEntry],
    defaults: &MimeDefaults,
    situation: &Situation,
) -> Result<(FileAction, Opened), String> {
    gate(situation)?;
    mind::here_verdict(&whole.label, home)?;
    mind::entry_verdict(&whole.label, &whole.name, home)?;
    let facts = facts_of(whole)?;
    let action = classify_with(&whole.name, defaults, installed);
    let opened = may_show(&whole.name, facts, mind::handler_of(&action), situation)?;
    Ok((action, opened))
}

/// `None` when this caller is not a mind in a turn the person started: the caller is then judged
/// by the checks `files_open` has always made. `Some` is the verdict of the show.
pub(crate) fn decide(
    ui: &crate::App,
    whole: &Whole,
    home: &Path,
    installed: &[DesktopEntry],
    defaults: &MimeDefaults,
) -> Option<Result<Approved, String>> {
    let (attached, situation) = crate::show_turn::place(ui, installed);
    if !crate::show_turn::in_persons_turn(&situation) {
        return None;
    }
    Some(approve(whole, home, installed, defaults, &situation).map(|(action, opened)| Approved { action, opened, attached }))
}

/// The one launch of a shown file: counted as a show of the turn, the receipt kept, and opened
/// as the person's own launch, on their desktop and never in Mind View. Only after `decide`.
pub(crate) fn launch(approved: &Approved, whole: &Whole) {
    crate::turn_source::note_shown(approved.attached.as_ref());
    tracing::info!(file = %whole.name, "{}", approved.opened.receipt);
    crate::mind_view::as_persons_launch(|| crate::wire::open_with::launch(&approved.action, &whole.name, &whole.full, None));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole_in(dir: &Path, name: &str) -> Whole {
        Whole { label: "~/site".into(), name: name.into(), full: dir.join(name) }
    }

    #[test]
    fn a_file_is_regular_or_it_is_told_why_not() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.html"), "x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let ok = facts_of(&whole_in(dir.path(), "a.html")).unwrap();
        assert!(ok.regular && !ok.executable);
        assert!(facts_of(&whole_in(dir.path(), "sub")).unwrap_err().contains("is not a file"));
        assert!(facts_of(&whole_in(dir.path(), "gone.html")).unwrap_err().starts_with("nothing called"));
    }

    #[test]
    fn the_execute_bit_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.html");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(facts_of(&whole_in(dir.path(), "a.html")).unwrap().executable);
    }

    /// The launch is made only inside the person's scope and only after the decision, and the
    /// decision is the one place that asks the turn's record.
    #[test]
    fn the_launch_is_the_persons_and_follows_the_decision() {
        let src = include_str!("control_files_show.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        assert_eq!(src.matches("as_persons_launch(").count(), 1);
        assert!(src.contains("note_shown("), "the three a turn count it");
        assert!(src.find("gate(situation)?").unwrap() < src.find("mind::here_verdict(").unwrap(), "the lock and the turn come before the path");
        let decide = &src[src.find("pub(crate) fn decide(").unwrap()..];
        let decide = &decide[..decide.find("\n}\n").unwrap()];
        assert!(decide.contains("show_turn::place(") && decide.contains("in_persons_turn("));
        assert!(!decide.contains("as_persons_launch("), "deciding opens nothing");
    }

    /// `files_open` asks this first for a mind, and its refusal outside the person's turn is the old one.
    #[test]
    fn files_open_asks_here_before_the_old_refusal() {
        let src = include_str!("control_files.rs");
        let open = &src[src.find("Action::new(\"files_open\"").unwrap()..];
        let open = &open[..open.find(".action(").unwrap_or(open.len())];
        let show = open.find("files_show::decide(").expect("files_open asks the show first");
        let old = open.find("files_open::check(").expect("and the old checks remain");
        assert!(show < old);
        assert!(open.find("hold_windows(\"files_open\")").unwrap() < show, "a waiting card holds the window first");
        assert!(open.contains("files_show::launch("));
        assert!(!open.contains(".risk("), "the grade of files_open is not changed here");
    }
}
