//! The window's own actions on the note that is open: its notebook and tags, saving it, the
//! Trash, a copy, a refresh, the preview and focus toggles, and its history.

use yantrik_app::intents::Intents;
use yantrik_ipc_contracts::action_kind::ActionKind;

use super::{act, add, arg, given};
use crate::command::Act;
use crate::Notes;

pub(super) fn table(table: &mut Intents<Notes>) {
    add(
        table,
        act(
            "notebook",
            "File the note that is open under a notebook, which is the section `set_folder \
             book:<name>` lists, and save it. It replaces whatever notebook it was in.",
        ).kind(ActionKind::Change)
        .arg(arg(
            "text",
            "The notebook's name, up to 80 characters; an empty string files the note under none.",
        )),
        |a| Ok(Act::Notebook(given(a, "text"))),
    );

    add(
        table,
        act(
            "tags",
            "Replace the tags on the note that is open and save it. Tags are searched by \
             `search` along with the note's text.",
        ).kind(ActionKind::Change)
        .arg(arg(
            "text",
            "Comma-separated tags, e.g. `work, ideas`, up to 512 characters; an empty string \
             clears them.",
        )),
        |a| Ok(Act::Tags(given(a, "text"))),
    );

    add(
        table,
        act(
            "save",
            "Write the note that is open to its file now instead of waiting for the 750 ms \
             autosave, and check that the bytes on disk are the text in the window.",
        ).kind(ActionKind::Change),
        |_| Ok(Act::Save),
    );

    add(
        table,
        // Sensitive: the note leaves the library and its file is removed from the notes
        // directory. It is not `dangerous` because `restore` puts back exactly this note from
        // the Trash record written before the file is unlinked.
        act(
            "trash",
            "Move the note that is open to the Trash: it leaves the library, its file is removed \
             from the notes directory, and `restore` puts it back.",
        ).kind(ActionKind::Delete)
        .risk("sensitive"),
        |_| Ok(Act::Trash),
    );

    add(
        table,
        // The shell's alone (`shell_only`): the take-back a receipt names for a `new_note` (#1554). Not
        // published, refused by `app.act` to every caller, run only by `app.press` from a person's press. It
        // moves the one note it is given to the Trash, only while the note still says what Y wrote.
        act(
            "take_back_note",
            "Move to the Trash one note a helper made, by its file name, while it is as it was made",
        ).kind(ActionKind::Delete)
        .shell_only()
        .arg(arg("id", "The note's file name, as the receipt kept it"))
        .arg(arg("key", "The key `new_note` answered with, which only this app can make")),
        |a| {
            let text = |k: &str| a.raw().get(k).and_then(|v| v.as_str()).unwrap_or_default().trim().to_string();
            Ok(Act::TakeBack { id: text("id"), key: text("key") })
        },
    );

    add(
        table,
        // The shell's alone (`shell_only`), like `take_back_note`: the take-back of one line `append` added (#1931).
        // Not published, refused by `app.act` to every caller, run only by `app.press`. It removes exactly
        // that text from the end of the open note, and only while the note is as `append` left it.
        act(
            "take_back_line",
            "Remove from the end of the open note exactly the text an append added, while the note is as that append left it",
        ).kind(ActionKind::Change)
        .shell_only()
        .arg(arg("id", "The note's file name, as `append` answered"))
        .arg(arg("key", "The key `append` answered with, which only this app can make"))
        .arg(arg("added", "Exactly the text the append added, its line break included")),
        |a| {
            let text = |k: &str| a.raw().get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            Ok(Act::TakeBackLine { id: text("id").trim().to_string(), key: text("key").trim().to_string(), added: text("added") })
        },
    );

    add(
        table,
        act(
            "restore",
            "Put the trashed note that is open back into the library, writing its file into the \
             notes directory again. It refuses rather than overwrite a note of the same filename.",
        ).kind(ActionKind::Change),
        |_| Ok(Act::Restore),
    );

    add(
        table,
        act(
            "copy",
            "Duplicate the note that is open as a new note with its own filename, save that, and \
             open it. Unsaved changes go with the copy — it is the way out of \"this note changed \
             on disk\" — and the original file is left as it is.",
        ).kind(ActionKind::Make),
        |_| Ok(Act::Copy),
    );

    add(
        table,
        act(
            "reload",
            "Re-read every note from the notes directory, picking up files changed outside this \
             window. The open note is saved first and stays open if its file is still there.",
        ).kind(ActionKind::Read),
        |_| Ok(Act::Reload),
    );

    add(
        table,
        act(
            "preview",
            "Turn the rendered Markdown preview of the open note on or off — it is a toggle, and \
             the answer says which it now is. The note itself is not changed.",
        ).kind(ActionKind::Read),
        |_| Ok(Act::Preview),
    );

    add(
        table,
        act(
            "focus",
            "Turn focus mode, which hides the library list and the side panels, on or off — it \
             is a toggle, and the answer says which it now is.",
        ).kind(ActionKind::Read),
        |_| Ok(Act::Focus),
    );

    add(
        table,
        act(
            "undo",
            "Take back the last change made to the note that is open in this window, and save \
             the result. The history is cleared whenever another note is opened.",
        ).kind(ActionKind::Change),
        |_| Ok(Act::Undo),
    );

    add(
        table,
        act(
            "redo",
            "Put back the change that `undo` took off the note that is open, and save the \
             result. Editing the note discards what redo was holding.",
        ).kind(ActionKind::Change),
        |_| Ok(Act::Redo),
    );
}
