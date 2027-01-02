//! Asking the person for a file: where to save the deck, or the picture beside a slide's text. The
//! desktop's file picker is asked in a job; when there is none to ask, the window asks for a path
//! in words.

use std::path::PathBuf;

use yantrik_app::effects::Effects;

use super::saving::{self, Target};
use super::{say, slides};
use crate::command::{AfterSave, Command};
use crate::deck::{Edits, EXTENSION, PICTURE};
use crate::files::names::expanded;
use crate::files::picker::{Choice, Wanted};
use crate::model::Model;
use crate::YPresent;

/// Asks for a file, one question at a time.
pub fn ask(m: &mut Model, fx: &mut Effects<YPresent>, canvas: &Edits, wanted: Wanted) {
    slides::typed(m, canvas);
    if m.picking {
        return;
    }
    m.picking = true;
    m.path_wanted = None;
    let ask = m.ask.clone();
    let lost = Command::Picked { wanted: wanted.clone(), choice: Choice::Unavailable("it did not answer".into()) };
    fx.spawn_or(lost, move |_| {
        let choice = ask(&wanted);
        Command::Picked { wanted, choice }
    });
}

/// The picker answered.
pub fn picked(m: &mut Model, fx: &mut Effects<YPresent>, wanted: Wanted, choice: Choice) {
    m.picking = false;
    match choice {
        // The picker has already asked about replacing a file that is there.
        Choice::Chosen(path) => take(m, fx, wanted, path, true),
        Choice::Cancelled => {}
        Choice::Unavailable(why) => {
            tracing::warn!(kind = yantrik_ipc_transport::service_kind(&why), "No file picker; asking for a typed path");
            let what = match &wanted {
                Wanted::SaveAs(_) => "Save the deck as",
                Wanted::Picture => "The picture's path",
            };
            m.path_wanted = Some((wanted, format!("{what} (the desktop's file picker could not be asked):")));
        }
    }
}

/// A path typed in the window's own question. Nobody has been asked about replacing a file.
pub fn entered(m: &mut Model, fx: &mut Effects<YPresent>, text: &str) {
    let Some((wanted, sentence)) = m.path_wanted.take() else { return };
    let path = expanded(text.trim());
    if !path.is_absolute() {
        say(m, "Give the whole path, from / or ~/.");
        m.path_wanted = Some((wanted, sentence));
        return;
    }
    take(m, fx, wanted, path, false);
}

fn take(m: &mut Model, fx: &mut Effects<YPresent>, wanted: Wanted, path: PathBuf, agreed: bool) {
    match wanted {
        Wanted::SaveAs(_) => {
            if m.busy.is_some() {
                return say(m, super::window::FILE_BUSY);
            }
            // A name without the extension is given it, and then it is not the name that was
            // agreed to replace.
            let named = path.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
            let path = if named { path } else { PathBuf::from(format!("{}.{EXTENSION}", path.display())) };
            saving::start(m, fx, Target::Path(path), agreed && named, AfterSave::Window(None), false);
        }
        Wanted::Picture => {
            let at = m.deck().current();
            if m.deck().current_slide().layout == PICTURE {
                m.deck_mut().set_picture(at, Some(path.to_string_lossy().into_owned()));
                m.notice.clear();
            }
        }
    }
}
