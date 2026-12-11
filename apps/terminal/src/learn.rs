//! What the Terminal learns from a shell's output, and what it makes of it (#1661, slice 1): the
//! commands that ran go to the history, and the text being typed becomes a suggestion.
//!
//! It runs in `frame::catch_up`, after a session's revision moved: at rest nothing calls it and
//! nothing is kept running. A Mind's copy learns nothing, and a shell a Mind opened is the Mind's,
//! not the person's: none of its commands are kept or suggested from. The suggestion is held in the
//! model for slice 2 to draw; `describe` does not read it.

use std::path::PathBuf;

use crate::model::Model;
use crate::shell_marks::Phase;
use crate::suggest::{self, Context};

pub fn learn(m: &mut Model) {
    if m.for_mind {
        return;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let Model { tabs, history, specs, .. } = m;
    for tab in tabs.iter_mut() {
        let revision = tab.session.revision();
        if revision == tab.learned {
            continue;
        }
        tab.learned = revision;
        if tab.owner.is_some() {
            continue;
        }
        let ran = tab.session.take_ran();
        if !ran.is_empty() {
            let private = yantrik_ipc_transport::privacy::is_private();
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            for r in &ran {
                history.record(r, at, private);
            }
        }
        let (typed, dir) = tab.session.marks(|marks, screen| {
            let typed = (marks.phase() == Phase::Typing).then(|| marks.typed(screen)).flatten();
            (typed, marks.dir().map(ToOwned::to_owned))
        });
        if typed == tab.typed {
            continue;
        }
        tab.suggestion = match &typed {
            Some(text) if !yantrik_ipc_transport::privacy::is_private() => {
                let dir = dir.unwrap_or_else(|| tab.facts.cwd.clone());
                let found = suggest::suggest(text, &Context { history: history.entries(), dir: &dir, home: home.as_deref(), specs });
                (!found.is_empty()).then_some(found)
            }
            _ => None,
        };
        tab.typed = typed;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::model::{Facts, Tab};
    use crate::session::Session;

    const SENTINEL: &str = "SENTINEL-1661";

    fn script() -> String {
        format!("{}/../../deploy/yantrik-os/terminal-shell-integration.bash", env!("CARGO_MANIFEST_DIR"))
    }

    /// A model with one real bash on a pty, started as the Terminal starts the person's shell
    /// (the integration as its rcfile), and its history in `data`.
    fn model(for_mind: bool, owner: Option<crate::owner::Owner>, data: &std::path::Path) -> Model {
        let mind = Arc::new(yantrik_mind::fake::FakeMind::new());
        let mut m = Model::new(crate::hub::Hub::default(), mind, for_mind);
        m.history = crate::history::History::load(data, None);
        m.specs = suggest::Specs::load(None);
        let session = Session::spawn_shell("/bin/bash", &["--rcfile", &script(), "-i"], std::path::Path::new("/tmp"), 24, 100, Arc::new(|| {})).unwrap();
        let revision = session.revision();
        m.tabs.push(Tab {
            id: 1,
            session: Arc::new(session),
            facts: Facts::default(),
            probing: false,
            due: false,
            revision,
            outside: owner.is_some(),
            owner,
            group: 1,
            suggestion: None,
            typed: None,
            learned: 0,
            selection: None,
        });
        m
    }

    fn until(m: &mut Model, what: &str, mut done: impl FnMut(&Model) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            learn(m);
            if done(m) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("never saw: {what}\n{}", m.tabs[0].session.snapshot().text);
    }

    fn type_into(m: &Model, text: &str) {
        m.tabs[0].session.write(text.as_bytes()).unwrap();
    }

    fn at_prompt(m: &Model) -> bool {
        m.tabs[0].session.marks(|marks, _| marks.phase() == Phase::Typing)
    }

    fn data(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-learn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_real_shell_teaches_the_prompt_the_commands_and_the_suggestion() {
        let d = data("real");
        let mut m = model(false, None, &d);
        until(&mut m, "the first prompt", at_prompt);
        // Run a command: it is kept, with where it ran and how it ended.
        type_into(&m, &format!("cd /usr && echo {SENTINEL}-a\r"));
        until(&mut m, "the command kept", |m| m.history.entries().iter().any(|e| e.command.ends_with("-a")));
        let e = m.history.entries().last().unwrap().clone();
        assert_eq!((e.status, e.dir.as_str()), (Some(0), "/tmp"), "{e:?}");
        type_into(&m, "false\r");
        until(&mut m, "a failed command kept", |m| m.history.entries().iter().any(|e| e.command == "false" && e.status == Some(1) && e.dir == "/usr"));
        // A line with a leading space is not kept.
        until(&mut m, "the prompt", at_prompt);
        type_into(&m, &format!(" echo {SENTINEL}-hidden\r"));
        std::thread::sleep(Duration::from_millis(300));
        type_into(&m, &format!("echo {SENTINEL}-after\r"));
        until(&mut m, "the next command kept", |m| m.history.entries().iter().any(|e| e.command.ends_with("-after")));
        assert!(!m.history.entries().iter().any(|e| e.command.contains("hidden")));
        // Half a line typed: the grey and the list, from history, in the shell's folder.
        until(&mut m, "the prompt", at_prompt);
        type_into(&m, &format!("echo {SENTINEL}-a"));
        until(&mut m, "the suggestion", |m| m.tabs[0].suggestion.is_some());
        type_into(&m, "\x15"); // ctrl-u clears the line
        until(&mut m, "the suggestion gone with the text", |m| m.tabs[0].suggestion.is_none());
        type_into(&m, "git ch");
        until(&mut m, "subcommands", |m| m.tabs[0].suggestion.as_ref().is_some_and(|s| s.rows.iter().any(|r| r.label == "checkout")));
        // The kept file is the person's alone.
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.join("history.jsonl")).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_minds_copy_and_a_minds_own_shell_learn_nothing() {
        for (name, for_mind, owner) in [("copy", true, None), ("own", false, Some(crate::owner::of_token("tok-1661")))] {
            let d = data(name);
            let mut m = model(for_mind, owner, &d);
            // Nothing learns in these, so wait for the shell's prompt on the session itself.
            let end = Instant::now() + Duration::from_secs(10);
            while !at_prompt(&m) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            type_into(&m, &format!("echo {SENTINEL}-{name}"));
            std::thread::sleep(Duration::from_millis(400));
            learn(&mut m);
            type_into(&m, "\r");
            std::thread::sleep(Duration::from_millis(400));
            learn(&mut m);
            assert!(m.history.entries().is_empty(), "{name}");
            assert!(m.tabs[0].suggestion.is_none(), "{name}");
            assert!(!d.join("history.jsonl").exists(), "{name}");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn a_minds_view_carries_none_of_what_was_kept_or_suggested() {
        let d = data("view");
        let mut m = model(false, None, &d);
        until(&mut m, "the first prompt", at_prompt);
        type_into(&m, &format!("echo {SENTINEL}-kept\r"));
        until(&mut m, "kept", |m| !m.history.entries().is_empty());
        until(&mut m, "the prompt", at_prompt);
        // `clear` so the screen, which a Mind may be shown, no longer holds the command.
        type_into(&m, "printf '\\033c'\r");
        std::thread::sleep(Duration::from_millis(300));
        type_into(&m, "echo SE");
        until(&mut m, "a suggestion", |m| m.tabs[0].suggestion.as_ref().is_some_and(|s| s.ghost.contains("NTINEL")));
        let suggestion = format!("{:?}", m.tabs[0].suggestion);
        assert!(suggestion.contains(SENTINEL), "there is something to leak: {suggestion}");
        let shown = serde_json::to_string(&crate::describe::view(&m)).unwrap();
        for word in ["suggestion", "ghost", "rows", "history", "typed", "NTINEL-1661-kept"] {
            assert!(!shown.contains(word), "describe carries {word}: {shown}");
        }
        // And for a Mind's copy the same view is masked as it always was.
        m.for_mind = true;
        let masked = serde_json::to_string(&crate::describe::view(&m)).unwrap();
        assert!(!masked.contains(SENTINEL), "{masked}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
