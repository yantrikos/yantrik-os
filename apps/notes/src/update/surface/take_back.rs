//! The shell's take-back of a note a helper made (#1554): `take_back_note`, run only by the shell's press.
//!
//! The note moves to the Trash, where `restore` puts it back, and only while it still says exactly what Y
//! wrote: the key `new_note` answered with is bound to the file name and to the note's text and sidecar
//! ([`crate::take_back_key`]). A note the person has edited since is theirs: nothing is moved, and the
//! refusal says why.

use yantrik_app::effects::Effects;

use super::{ask, refuse};
use crate::model::{Expect, Model};
use crate::Notes;

/// What a take-back says when the key does not open the note as it is now.
pub(in crate::update) const NOT_AS_MADE: &str = "That note is not as it was made — it was changed since, or this is not a take-back this app made — so it was left where it is.";

pub(super) fn act(m: &mut Model, fx: &mut Effects<Notes>, id: &str, key: &str) {
    if !m.ready {
        return refuse(m, fx, "The library is unavailable; nothing was taken back.".into());
    }
    let Some(note) = m.library.iter().find(|n| n.id == id).cloned() else {
        return refuse(m, fx, "That note is not in the library any more, so there is nothing to take back.".into());
    };
    if note.trash {
        return refuse(m, fx, "That note is already in the Trash.".into());
    }
    // Typed into a window and not saved: the person is editing it.
    if m.current().is_some_and(|c| c.id() == id && c.unsaved()) {
        return refuse(m, fx, NOT_AS_MADE.into());
    }
    ask(m, fx, Expect::Trashed { id: id.to_string(), title: note.content.title(), path: m.vault.dir().join(id) });
    // What the files hold now decides, read in the store's job: the library's copy is not kept up with a save.
    super::super::library::take_back_note(m, fx, id.to_string(), key.to_string());
}
