//! Which notes name which: a note names another by `[[Title]]`, or by its exact title inside
//! double quotes (straight or curly), which is how a mind cites a note today.
//!
//! Worked from the library the store has already read, never from the files. What each note cites
//! is read once, and again only for a note whose entry changed (its time, size or place); the open
//! note, which may have text not yet saved, is read from the window's own text. The work is
//! bounded: only the first [`READ_CHARS`] characters of a note are read, at most [`CITES`] names
//! are kept from one, and at most [`SHOWN`] links are drawn on each side. A note in the Trash
//! names nothing and is named by nothing.

use std::collections::{BTreeMap, HashMap};

use crate::note::Note;
use crate::view::page::Link;

/// How much of one note is read for the names in it.
pub const READ_CHARS: usize = 64 * 1024;
/// How many names are kept from one note.
pub const CITES: usize = 64;
/// How many links the page draws on each side.
pub const SHOWN: usize = 24;
/// The longest title a quote or a wikilink may hold (the longest title there is).
pub const TITLE_CHARS: usize = 160;

/// A name as a note wrote it. A wikilink matches a title whatever its case; a quote matches it
/// exactly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cite {
    Wiki(String),
    Quoted(String),
}

impl Cite {
    fn of_title(title: &str) -> [Cite; 2] {
        [Cite::Wiki(title.trim().to_lowercase()), Cite::Quoted(title.trim().to_string())]
    }
}

/// The names `text` holds, in the order they first appear, with no repeats.
pub fn cites(text: &str) -> Vec<Cite> {
    let end = text.char_indices().nth(READ_CHARS).map_or(text.len(), |(i, _)| i);
    let text = &text[..end];
    let mut found: Vec<Cite> = Vec::new();
    let keep = |cite: Cite, found: &mut Vec<Cite>| {
        if found.len() < CITES && !found.contains(&cite) {
            found.push(cite);
        }
    };
    let mut rest = text;
    // Wikilinks: `[[Title]]`, `[[Title|words]]`.
    while let Some(open) = rest.find("[[") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("]]") else { break };
        let inner = after[..close].split('|').next().unwrap_or("").trim();
        if !inner.is_empty() && inner.chars().count() <= TITLE_CHARS && !inner.contains('\n') {
            keep(Cite::Wiki(inner.to_lowercase()), &mut found);
        }
        rest = &after[close + 2..];
    }
    // Quotes: "Title", “Title”. A title never spans lines, so a quote opens and closes on its own
    // line: a stray one swallows nothing after it, and an unclosed one scans only its line.
    for line in text.split(['\n', '\r']) {
        let mut rest = line;
        while let Some((i, c)) = rest.char_indices().find(|(_, c)| matches!(c, '"' | '\u{201C}')) {
            let closer = if c == '"' { '"' } else { '\u{201D}' };
            let tail = &rest[i + c.len_utf8()..];
            let Some(len) = tail.find(closer) else { break };
            let inner = &tail[..len];
            if !inner.trim().is_empty() && inner.chars().count() <= TITLE_CHARS {
                keep(Cite::Quoted(inner.trim().to_string()), &mut found);
            }
            rest = &tail[len + closer.len_utf8()..];
        }
    }
    found
}

/// What one library entry looked like when it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    modified: u64,
    size: usize,
}

/// The names of the whole library.
#[derive(Debug, Default)]
pub struct Names {
    seen: BTreeMap<String, Seen>,
    /// What each live note cites, by file name.
    cited: HashMap<String, Vec<Cite>>,
    /// Which live notes cite each name.
    by_cite: HashMap<Cite, Vec<String>>,
    /// Each live note's file name by its title's two spellings; the first listed wins.
    titles: HashMap<Cite, String>,
    /// Each live note's title, by file name.
    title_of: HashMap<String, String>,
}

impl Names {
    /// Brings the names up to date with `library`: only notes whose entry changed are read again.
    pub fn sync(&mut self, library: &[Note]) {
        let live_count = library.iter().filter(|n| !n.trash).count();
        let unchanged = self.seen.len() == live_count
            && library.iter().filter(|n| !n.trash).all(|n| self.seen.get(&n.id).is_some_and(|s| *s == seen(n)));
        if unchanged {
            return;
        }
        let live: Vec<&Note> = library.iter().filter(|n| !n.trash).collect();
        let still: std::collections::HashSet<&str> = live.iter().map(|n| n.id.as_str()).collect();
        let gone: Vec<String> = self.seen.keys().filter(|id| !still.contains(id.as_str())).cloned().collect();
        for id in gone {
            self.forget(&id);
        }
        for n in &live {
            let now = seen(n);
            if self.seen.get(&n.id) == Some(&now) {
                continue;
            }
            self.forget(&n.id);
            let found = cites(&n.content.text);
            for c in &found {
                self.by_cite.entry(c.clone()).or_default().push(n.id.clone());
            }
            self.cited.insert(n.id.clone(), found);
            self.seen.insert(n.id.clone(), now);
        }
        // Titles are cheap to take again: they come from the first heading of each note.
        self.titles.clear();
        self.title_of.clear();
        for n in &live {
            let title = n.title();
            for c in Cite::of_title(&title) {
                self.titles.entry(c).or_insert_with(|| n.id.clone());
            }
            self.title_of.insert(n.id.clone(), title);
        }
    }

    fn forget(&mut self, id: &str) {
        self.seen.remove(id);
        for c in self.cited.remove(id).unwrap_or_default() {
            if let Some(v) = self.by_cite.get_mut(&c) {
                v.retain(|x| x != id);
                if v.is_empty() {
                    self.by_cite.remove(&c);
                }
            }
        }
    }

    /// The notes `text` (the open note `id`, as it is now) names.
    pub fn names(&self, id: &str, text: &str) -> Vec<Link> {
        let mut links: Vec<Link> = vec![];
        for c in cites(text) {
            let Some(other) = self.titles.get(&c) else { continue };
            if other != id && !links.iter().any(|l| l.id == *other) {
                links.push(self.link(other));
            }
        }
        links.truncate(SHOWN);
        links
    }

    /// The file name of the live note a wikilink `[[title]]` names (any case), if there is one.
    pub fn resolve(&self, title: &str) -> Option<&str> {
        self.titles.get(&Cite::Wiki(title.trim().to_lowercase())).map(String::as_str)
    }

    /// The notes that name the open note `id`, whose title is `title` now.
    pub fn named_by(&self, id: &str, title: &str) -> Vec<Link> {
        let mut ids: Vec<&String> = vec![];
        for c in Cite::of_title(title) {
            for other in self.by_cite.get(&c).into_iter().flatten() {
                if other != id && !ids.contains(&other) {
                    ids.push(other);
                }
            }
        }
        // The library's own order, which does not move with the hash map.
        ids.sort();
        ids.into_iter().take(SHOWN).map(|other| self.link(other)).collect()
    }

    fn link(&self, id: &str) -> Link {
        Link { id: id.to_string(), title: self.title_of.get(id).cloned().unwrap_or_default() }
    }
}

fn seen(n: &Note) -> Seen {
    Seen { modified: n.modified, size: n.content.text.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, text: &str, trash: bool) -> Note {
        let mut n = Note { id: id.into(), trash, stored: true, ..Note::default() };
        n.content.text = text.into();
        n
    }

    #[test]
    fn a_stray_quote_swallows_nothing_on_the_next_line() {
        let found = cites("He said \"hi and left.\nLater see \"Pump quote\" ok.\n");
        assert_eq!(found, [Cite::Quoted("Pump quote".into())]);
    }

    #[test]
    fn unclosed_curly_quotes_are_read_a_line_each_not_to_the_end() {
        let text = "see \"Real\"\n".to_string() + &"\u{201C}open and never closed\n".repeat(20_000);
        let at = std::time::Instant::now();
        let found = cites(&text);
        assert_eq!(found, [Cite::Quoted("Real".into())]);
        assert!(at.elapsed() < std::time::Duration::from_millis(500), "{:?}", at.elapsed());
    }

    fn ids(links: &[Link]) -> Vec<&str> {
        links.iter().map(|l| l.id.as_str()).collect()
    }

    #[test]
    fn wikilinks_and_quoted_titles_are_names() {
        let found = cites("See [[Pump quote]] and [[ this week |the calendar]] and \"Exact\" and “Curly one”.");
        assert_eq!(
            found,
            [
                Cite::Wiki("pump quote".into()),
                Cite::Wiki("this week".into()),
                Cite::Quoted("Exact".into()),
                Cite::Quoted("Curly one".into()),
            ]
        );
        assert!(cites("an \"unclosed quote and [[unclosed link").is_empty());
        assert!(cites("two \"A\" \"B\"").len() == 2);
    }

    #[test]
    fn a_note_names_and_is_named_by_notes_in_the_library() {
        let library = vec![
            note("a.md", "# Brief\n\nUses [[pump quote]] and \"This week's calendar\".\n", false),
            note("b.md", "# Pump quote\n\nQuote.\n", false),
            note("c.md", "# This week's calendar\n\nSee \"Brief\".\n", false),
            note("d.md", "# Other\n\nSays \"pump quote\" in lower case: not exact.\n", false),
        ];
        let mut names = Names::default();
        names.sync(&library);
        assert_eq!(ids(&names.names("a.md", &library[0].content.text)), ["b.md", "c.md"]);
        assert_eq!(ids(&names.named_by("a.md", "Brief")), ["c.md"]);
        assert_eq!(ids(&names.named_by("b.md", "Pump quote")), ["a.md"]);
        assert_eq!(names.names("a.md", &library[0].content.text)[0].title, "Pump quote");
    }

    #[test]
    fn a_note_in_the_trash_names_nothing_and_is_named_by_nothing() {
        let library = vec![
            note("a.md", "# A\n\n[[B]] and [[Gone]]\n", false),
            note("b.md", "# B\n\n[[A]]\n", false),
            note("gone.md", "# Gone\n\n[[A]]\n", true),
        ];
        let mut names = Names::default();
        names.sync(&library);
        assert_eq!(ids(&names.names("a.md", &library[0].content.text)), ["b.md"]);
        assert_eq!(ids(&names.named_by("a.md", "A")), ["b.md"]);
    }

    #[test]
    fn a_note_never_names_itself_and_a_changed_note_is_read_again() {
        let mut library = vec![note("a.md", "# A\n\n[[A]] [[B]]\n", false), note("b.md", "# B\n", false)];
        let mut names = Names::default();
        names.sync(&library);
        assert_eq!(ids(&names.names("a.md", &library[0].content.text)), ["b.md"]);
        assert!(names.named_by("a.md", "A").is_empty());
        library[1].content.text = "# B\n\nnow [[A]]\n".into();
        library[1].modified = 5;
        names.sync(&library);
        assert_eq!(ids(&names.named_by("a.md", "A")), ["b.md"]);
        library.remove(1);
        names.sync(&library);
        assert!(names.named_by("a.md", "A").is_empty());
    }

    #[test]
    fn the_work_is_capped() {
        let many: String = (0..200).map(|i| format!("[[n{i}]] ")).collect();
        assert_eq!(cites(&many).len(), CITES);
        let far = format!("{}[[late]]", "x".repeat(READ_CHARS + 10));
        assert!(cites(&far).is_empty());
    }
}
