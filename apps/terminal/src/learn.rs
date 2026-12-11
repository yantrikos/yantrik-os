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
