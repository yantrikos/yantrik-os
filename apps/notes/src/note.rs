//! A note as the vault holds it: Markdown text in `<id>.md`, and a `.meta` sidecar of `key:value`
//! lines (`notebook`, `tags`, `pinned`).

/// The sidecar keys that say who wrote a note and when.
pub const AUTHOR: &str = "author";
pub const WRITTEN: &str = "written";
/// When a person last edited a note of Y's.
pub const EDITED: &str = "edited";
/// The `author` value of a note an agent wrote.
pub const AUTHOR_Y: &str = "y";

/// What one note says: the content of an open document, and of every library entry. Serialised
/// in the document's draft (`documents::Envelope`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoteText {
    pub text: String,
    pub meta: String,
}

impl NoteText {
    /// The first `# heading` line, or "Untitled": what the library lists the note by.
    pub fn title(&self) -> String {
        self.text
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Untitled")
            .trim()
            .chars()
            .take(160)
            .collect()
    }

    /// One `key:value` line of the sidecar, trimmed; empty when there is none.
    pub fn field(&self, key: &str) -> String {
        self.meta
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}:")))
            .unwrap_or("")
            .trim()
            .into()
    }

    /// Sets one sidecar line. The line moves to the end, as it always has: the sidecar's order is
    /// part of what is compared with the file, so it must not change with this code.
    pub fn set_field(&mut self, key: &str, value: &str) {
        let mut lines: Vec<_> = self
            .meta
            .lines()
            .filter(|l| !l.starts_with(&format!("{key}:")))
            .map(String::from)
            .collect();
        lines.push(format!("{key}:{}", value.replace(['\r', '\n'], " ")));
        self.meta = lines.join("\n") + "\n";
    }

    /// Records that an agent wrote this note, as `author:y` and `written:<seconds>`. A later agent
    /// write replaces the time and clears `edited`: Y's is the latest hand on it.
    pub fn mark_written_by_y(&mut self, at: u64) {
        self.remove_field(EDITED);
        self.set_field(AUTHOR, AUTHOR_Y);
        self.set_field(WRITTEN, &at.to_string());
    }

    /// A person changed the text of a note Y wrote: `author:y` stays, and `edited:<seconds>` says
    /// when. A note nobody marked as Y's is left as it is. (Provisional product rule.)
    pub fn mark_edited_by_person(&mut self, at: u64) {
        if self.written_by_y() {
            self.set_field(EDITED, &at.to_string());
        }
    }

    /// A write by an agent (`by_y`) or by a person, as it changes the sidecar's record.
    pub fn wrote(&mut self, by_y: bool, at: u64) {
        if by_y {
            self.mark_written_by_y(at);
        } else {
            self.mark_edited_by_person(at);
        }
    }

    /// This content as the one who copied it owns it: a person's copy carries no author, `written`
    /// or `edited`; an agent's copy of anything is Y's.
    pub fn owned_by_copier(&mut self, by_y: bool, at: u64) {
        for key in [AUTHOR, WRITTEN, EDITED] {
            self.remove_field(key);
        }
        if by_y {
            self.mark_written_by_y(at);
        }
    }

    /// Drops one sidecar line, and the others keep their order.
    pub fn remove_field(&mut self, key: &str) {
        let prefix = format!("{key}:");
        let kept: Vec<&str> = self.meta.lines().filter(|l| !l.starts_with(&prefix)).collect();
        self.meta = if kept.is_empty() { String::new() } else { kept.join("\n") + "\n" };
    }

    /// Whether the sidecar says an agent wrote this note. This is a hint for the list, read from a
    /// plain file anyone can edit: it is not an attestation that an agent wrote it.
    pub fn written_by_y(&self) -> bool {
        self.field(AUTHOR) == AUTHOR_Y
    }

    /// When Y wrote it (seconds since the epoch), if the sidecar says so and the time reads.
    pub fn written_at(&self) -> Option<u64> {
        if !self.written_by_y() {
            return None;
        }
        self.field(WRITTEN).parse().ok()
    }

    /// When a person last edited the text of a note of Y's, if the sidecar says so and it reads.
    pub fn edited_at(&self) -> Option<u64> {
        if !self.written_by_y() {
            return None;
        }
        self.field(EDITED).parse().ok()
    }

    pub fn pinned(&self) -> bool {
        self.field("pinned") == "true"
    }

    pub fn words(&self) -> usize {
        self.text.split_whitespace().count()
    }
}

/// One note in the library: its file name, what it holds, when it was last written, and whether
/// it is in the Trash.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Note {
    /// The file name in the vault, `note-….md`.
    pub id: String,
    pub content: NoteText,
    /// Seconds since the epoch; 0 for a note not yet written.
    pub modified: u64,
    pub trash: bool,
    /// Whether `content` is what the vault holds. A note made here (new, a copy) is listed at
    /// once and is not on disk until its first save lands.
    pub stored: bool,
}

/// A note Notes made to keep someone's text aside, as its file name says: the copy *Keep mine as a
/// copy*, *Save as new* and *Save a copy* make (`copy-…`), or the note a recovery makes
/// (`recovered-…`: *Take theirs*, text typed while a note went to the Trash, an interrupted save's
/// journal). Its text keeps the title it was written with, so its card says which it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Copy,
    Recovered,
}

impl Kept {
    /// What its file name starts with, before the `-`.
    pub fn prefix(self) -> &'static str {
        match self {
            Kept::Copy => "copy",
            Kept::Recovered => "recovered",
        }
    }

    /// A new file name of this kind.
    pub fn new_id(self) -> String {
        format!("{}-{}.md", self.prefix(), uuid7::uuid7())
    }

    /// Which kind `id` names, if it is one.
    pub fn of(id: &str) -> Option<Kept> {
        [Kept::Copy, Kept::Recovered].into_iter().find(|k| id.strip_prefix(k.prefix()).is_some_and(|r| r.starts_with('-')))
    }
}

impl Note {
    /// A fresh page titled `title`, under a new file name.
    /// A fresh page an agent made: blank, and marked as Y's at `at`.
    pub fn blank_by_y(title: &str, at: u64) -> Note {
        let mut note = Note::blank(title);
        note.content.mark_written_by_y(at);
        note
    }

    pub fn blank(title: &str) -> Note {
        Note {
            id: format!("note-{}.md", uuid7::uuid7()),
            content: NoteText {
                text: format!("# {}\n\n", title.replace(['\r', '\n'], " ")),
                meta: String::new(),
            },
            ..Note::default()
        }
    }

    pub fn title(&self) -> String {
        self.content.title()
    }

    pub fn field(&self, key: &str) -> String {
        self.content.field(key)
    }
}

/// Seconds since the epoch, as `modified` counts them.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
