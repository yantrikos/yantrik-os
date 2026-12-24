//! `files_find {words, path?}` (#1907): names under a folder that hold all the words. Safe, read
//! only, names only, and no screen is read or moved.
//!
//! The walk, its bounds and its rule live in `yantrik-file-find`, which is built and tested on its
//! own; this is the shell's side of it: who is calling, and the Mind's rule for the folder it is
//! asked to start in (`control_files_mind::open_verdict`, the rule `files_list` uses, which the
//! walk asks again at every folder it enters). The caller is asked once and that answer goes to both
//! the judging of the root and the walk, never forced.

use std::path::{Path, PathBuf};

use serde_json::Value;
use yantrik_file_find::{answer, Plan, LIMITS};

use crate::control_files_mind as mind;

/// The caller's side of `files_find`, with the caller given: the arguments, then the root judged by
/// the rule `files_list` uses (for a Mind: the home, outside its protected places, links followed).
pub(crate) fn plan(args: &Value, for_mind: bool, home: &Path) -> Result<Plan, String> {
    yantrik_file_find::plan(args, home, |root| if for_mind { mind::open_verdict(root, home) } else { Ok(()) })
}

/// `files_find`: the root is judged here, on the caller's thread, and the walk runs off the UI
/// thread so a slow mount cannot freeze the desktop.
pub(crate) fn run(args: &Value) -> Result<Value, String> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let for_mind = mind::a_mind_is_calling();
    let plan = plan(args, for_mind, &home)?;
    crate::control_files_cursor::deferred(move || Ok(answer(&plan, for_mind, &home, &LIMITS)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    fn names(answer: &Value) -> Vec<String> {
        answer["found"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string()).collect()
    }

    /// `files_find` as a Mind, whole, with the shell's own rule for the root (`open_verdict`): the
    /// root is judged, and the answer carries nothing the rule hides.
    #[test]
    fn find_as_a_mind_judges_the_root_with_the_rule_files_list_uses() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let outside = tempfile::tempdir().unwrap();
        touch(&h.join("docs/lighthouse ok.txt"));
        touch(&h.join("Pictures/Screenshots/lighthouse shot.png"));
        touch(&h.join(".ssh/lighthouse key"));
        touch(&outside.path().join("lighthouse out.txt"));
        std::os::unix::fs::symlink(outside.path(), h.join("out")).unwrap();
        let args = |path: &str| json!({ "words": "lighthouse", "path": path });
        let at = |path: &str, mind: bool| plan(&args(path), mind, h).map(|p| answer(&p, mind, h, &LIMITS));
        let home_s = h.display().to_string();
        for root in [
            outside.path().display().to_string(),
            "/etc".to_string(),
            format!("{home_s}/Pictures/Screenshots"),
            format!("{home_s}/.ssh"),
            format!("{home_s}/out"),
            format!("{home_s}/nothing-here"),
            format!("{home_s}/docs/lighthouse ok.txt"),
            "~/../x".to_string(),
            "relative/dir".to_string(),
        ] {
            assert!(at(&root, true).is_err(), "a Mind is refused {root}");
        }
        assert!(at(&outside.path().display().to_string(), false).is_ok());
        assert!(at("~/../x", false).is_err() && at("relative/dir", false).is_err());
        let all_of_it = at("~", true).unwrap();
        assert_eq!(names(&all_of_it), ["lighthouse ok.txt"]);
        for leak in ["Screenshots", ".ssh", "shot", "out.txt", "/out"] {
            assert!(!all_of_it.to_string().contains(leak), "{leak}: {all_of_it}");
        }
        assert_eq!(names(&at("~", false).unwrap()).len(), 2);
        // The refusal for a root is the shell's sentence, the one `files_list` gives.
        let refused = at(&format!("{home_s}/.ssh"), true).err().unwrap();
        assert!(refused.contains("a mind's Files stays in the person's home"), "{refused}");
        // `run` asks who is calling, and gives that answer to both the judging and the walk.
        let src = include_str!("control_files_find.rs");
        let run = &src[src.find("pub(crate) fn run(").unwrap()..src.find("#[cfg(test)]").unwrap()];
        assert!(run.contains("let for_mind = mind::a_mind_is_calling();"), "{run}");
        assert!(run.contains("plan(args, for_mind, &home)") && run.contains("answer(&plan, for_mind, &home, &LIMITS)"), "{run}");
        assert!(!run.contains("false"), "for_mind is never forced: {run}");
    }

    #[test]
    fn nothing_here_reaches_the_screen() {
        let src = include_str!("control_files_find.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        for token in ["get_current_screen", "set_current_screen", "ensure_files_screen", "invoke_", "get_file_browser", "ui."] {
            assert!(!src.contains(token), "control_files_find must not touch the screen: `{token}`");
        }
    }
}
