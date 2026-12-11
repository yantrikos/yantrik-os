//! The open note as a page: its blocks, the line under its title, and the notes it names and is
//! named by. Built where the document changes while it is read, and nowhere else: no timer.

use super::Model;
use crate::note::now;
use crate::view::listing;
use crate::view::page::{blocks, linked, Page};

/// The page of the focused window's note, as the window shows it now. `None` with no note open.
pub fn make(m: &mut Model) -> Option<Page> {
    let note = m.shown_note_in(&m.pane)?;
    // Only a note read by name is looked up in the library; the library's own entries are as the
    // store read them, and the open note's text is the window's.
    m.names.sync(&m.library);
    let title = note.title();
    let (names, named_by) = if note.trash {
        (vec![], vec![])
    } else {
        (m.names.names(&note.id, &note.content.text), m.names.named_by(&note.id, &title))
    };
    let notebook = note.field("notebook");
    let tags = note.field("tags");
    let mut meta = vec![
        if notebook.is_empty() { "Unfiled".to_string() } else { notebook },
        if tags.is_empty() { "no tags".to_string() } else { tags },
    ];
    if note.modified > 0 {
        if let Some(at) = chrono::DateTime::from_timestamp(note.modified as i64, 0) {
            meta.push(format!("edited {}", at.with_timezone(&chrono::Local).format("%-d %b, %H:%M")));
        }
    }
    let (_, by_y, _, _) = listing::ink(&note, now());
    Some(Page {
        blocks: linked(blocks(&note.content.text, &title), &|name| m.names.resolve(name).map(str::to_string)),
        meta: meta.join(" · "),
        by_y: by_y.to_string(),
        names,
        named_by,
    })
}
