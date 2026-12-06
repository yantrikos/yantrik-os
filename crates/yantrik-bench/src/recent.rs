//! The one thing the Continue row offers.
//!
//! The desktop's Continue row used to read the Lens's recents, which the Lens empties when it
//! closes, so the row was there while the Lens was open and gone the moment it was not. It has
//! a record of its own now: the last file or app the person opened, kept in
//! `~/.yantrik/last_opened.json` and read back at the next start.
//!
//! What is kept is a name to show and what to open. Not a URL (a link can carry a token) and
//! not what was typed into the Lens. A file is offered only while it is still there.

use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::items::display_name;

const MAX_BYTES: u64 = 16 * 1024;
const MAX_TEXT: usize = 120;

/// What Continue would open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    File { path: String },
    App { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastOpened {
    pub target: Target,
    /// What the row says: the file's name, or the app's.
    pub title: String,
    /// Where it is, or what it is: "Desktop", "Notes".
    pub subtitle: String,
    /// Seconds since the epoch.
    pub at: u64,
}

impl LastOpened {
    pub fn new(target: Target, title: &str, subtitle: &str, at: u64) -> LastOpened {
        let title = readable_title(&target, title);
        LastOpened { target, title: clip(&display_name(&title)), subtitle: clip(&display_name(subtitle)), at }
    }

    /// Whether it can still be offered: an app always can (the shell checks it launches); a file
    /// only while it exists.
    pub fn is_open_able(&self) -> bool {
        match &self.target {
            Target::File { path } => std::fs::symlink_metadata(path).is_ok(),
            Target::App { .. } => true,
        }
    }
}

/// What the row says for `title`: a folder named like a prepared one (`2026-11-26-record-the-demo`)
/// is a day and a slug, not a name. Its summary's first heading is its title; without one, the
/// slug's words without the day. Any other name is its own.
fn readable_title(target: &Target, title: &str) -> String {
    let Some(slug) = dated_slug(title) else { return title.to_string() };
    // A dated file ("2026-11-26-notes.md") is a file's name; only a folder is a day and a slug.
    let is_folder = matches!(target, Target::File { path } if Path::new(path).is_dir() || !Path::new(path).exists());
    if !is_folder {
        return title.to_string();
    }
    if let Target::File { path } = target {
        let heading = std::fs::read_to_string(Path::new(path).join("summary.md")).ok().and_then(|text| {
            text.lines().find_map(|l| l.strip_prefix("# ").map(|h| h.trim().to_string()).filter(|h| !h.is_empty()))
        });
        if let Some(h) = heading {
            return h;
        }
    }
    let words = slug.replace('-', " ");
    let mut chars = words.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or(words)
}

/// `record-the-demo` from `2026-11-26-record-the-demo`; `None` for a name with no day and slug
/// (a dated file such as `2026-11-26.md` is a name). Whatever the slug holds ("v1.2") it is kept.
fn dated_slug(name: &str) -> Option<&str> {
    let b = name.as_bytes();
    let day = b.len() > 11 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-' && b[8..10].iter().all(u8::is_ascii_digit) && b[10] == b'-';
    day.then(|| &name[11..])
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_TEXT).collect()
}

/// The record at `path`, or `None` when there is none or it is not one.
pub fn load(path: &Path) -> Option<LastOpened> {
    let mut text = String::new();
    std::fs::File::open(path).ok()?.take(MAX_BYTES).read_to_string(&mut text).ok()?;
    let mut record: LastOpened = serde_json::from_str(&text).ok()?;
    // A record saved before titles were cleaned may hold a folder's date-slug.
    record.title = clip(&display_name(&readable_title(&record.target, &record.title)));
    Some(record)
}

pub fn save(path: &Path, record: &LastOpened) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::atomic::write(path, &serde_json::to_vec(record).map_err(std::io::Error::other)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_thing_opened_comes_back_after_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join(".yantrik/last_opened.json");
        let rec = LastOpened::new(Target::File { path: "/h/Desktop/summit.blend".into() }, "summit.blend", "Desktop", 100);
        save(&p, &rec).unwrap();
        assert_eq!(load(&p), Some(rec));
        let app = LastOpened::new(Target::App { id: "notes".into() }, "Notes", "App", 200);
        save(&p, &app).unwrap();
        assert_eq!(load(&p), Some(app), "only the last one is kept");
    }

    #[test]
    fn a_missing_or_foreign_file_is_no_record() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(&tmp.path().join("none.json")), None);
        std::fs::write(tmp.path().join("x.json"), "{\"hello\": 1}").unwrap();
        assert_eq!(load(&tmp.path().join("x.json")), None);
    }

    #[test]
    fn a_file_is_offered_only_while_it_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("a.txt");
        std::fs::write(&f, "x").unwrap();
        let rec = LastOpened::new(Target::File { path: f.to_string_lossy().into_owned() }, "a.txt", "", 1);
        assert!(rec.is_open_able());
        std::fs::remove_file(&f).unwrap();
        assert!(!rec.is_open_able());
    }

    #[test]
    fn a_prepared_folder_is_offered_by_its_summarys_title_never_its_slug() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("2026-11-26-record-the-60-s-demo-video");
        std::fs::create_dir(&dir).unwrap();
        let folder = Target::File { path: dir.to_string_lossy().into_owned() };
        // Without a summary: the slug's words, without the date.
        let rec = LastOpened::new(folder.clone(), "2026-11-26-record-the-60-s-demo-video", "Desktop", 1);
        assert_eq!(rec.title, "Record the 60 s demo video");
        // With one: its first heading.
        std::fs::write(dir.join("summary.md"), "\n# Demo video: the plan\n\nText").unwrap();
        assert_eq!(LastOpened::new(folder, "2026-11-26-record-the-60-s-demo-video", "Desktop", 1).title, "Demo video: the plan");
        // A file or an app with an ordinary name is said as it is, and so is a dated note's title.
        assert_eq!(LastOpened::new(Target::App { id: "n".into() }, "Notes", "App", 1).title, "Notes");
        assert_eq!(LastOpened::new(Target::File { path: "/nowhere/2026-11-26.md".into() }, "2026-11-26.md", "", 1).title, "2026-11-26.md");
        assert!(!LastOpened::new(Target::File { path: "/nowhere/x".into() }, "2026-11-26-a-b", "", 1).title.contains("2026"));
    }

    #[test]
    fn a_record_saved_with_a_slug_title_is_read_back_with_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("2026-11-26-record-the-v1.2-demo");
        std::fs::create_dir(&dir).unwrap();
        let p = tmp.path().join("last_opened.json");
        let old = LastOpened { target: Target::File { path: dir.to_string_lossy().into_owned() }, title: "2026-11-26-record-the-v1.2-demo".into(), subtitle: "Desktop".into(), at: 1 };
        save(&p, &old).unwrap();
        let back = load(&p).unwrap();
        assert_eq!(back.title, "Record the v1.2 demo", "the dot does not keep the date");
        assert!(!back.title.contains("2026"));
        // A dated file keeps its name.
        let file = tmp.path().join("2026-11-26-notes.md");
        std::fs::write(&file, "x").unwrap();
        let rec = LastOpened::new(Target::File { path: file.to_string_lossy().into_owned() }, "2026-11-26-notes.md", "", 1);
        assert_eq!(rec.title, "2026-11-26-notes.md");
    }

    #[test]
    fn the_words_are_cleaned_and_cut() {
        let rec = LastOpened::new(Target::App { id: "x".into() }, &format!("a\u{202e}b{}", "z".repeat(500)), "ok", 1);
        assert!(rec.title.starts_with("a\u{fffd}b") && rec.title.chars().count() == MAX_TEXT);
    }
}
