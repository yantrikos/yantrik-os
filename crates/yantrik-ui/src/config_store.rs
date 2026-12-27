//! Bounded, conflict-aware publication of private YAML preferences.
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
const LIMIT: usize = 256 * 1024;
static FILES: OnceLock<Mutex<HashMap<PathBuf, PreferenceFile>>> = OnceLock::new();
pub struct PreferenceFile {
    path: PathBuf,
    baseline: Option<String>,
}
fn read(path: &Path) -> Result<Option<String>, String> {
    let mut f = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Cannot read preferences: {e}")),
    };
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > LIMIT as u64 {
        return Err("Preferences must be a regular UTF-8 file of at most 256 KiB.".into());
    }
    let mut text = String::new();
    Read::by_ref(&mut f)
        .take(LIMIT as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Preferences are not valid UTF-8.")?;
    if text.len() > LIMIT {
        return Err("Preferences exceed 256 KiB.".into());
    }
    Ok(Some(text))
}
impl PreferenceFile {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let baseline = read(&path)?;
        Ok(Self { path, baseline })
    }
    pub fn content(&self) -> Option<&str> {
        self.baseline.as_deref()
    }
    pub fn save(&mut self, yaml: &str) -> Result<(), String> {
        if yaml.len() > LIMIT {
            return Err("Preferences exceed 256 KiB.".into());
        }
        let current = read(&self.path)?;
        if current != self.baseline {
            return Err("Preferences changed on disk. Changes in this session were not saved; try again.".into());
        }
        let mut existing = match current.as_deref() {
            Some(s) => serde_yaml::from_str::<serde_yaml::Mapping>(s).map_err(|_| {
                "Existing preferences contain invalid YAML and have been preserved."
            })?,
            None => serde_yaml::Mapping::new(),
        };
        let changes: serde_yaml::Mapping =
            serde_yaml::from_str(yaml).map_err(|_| "Cannot serialize preferences.")?;
        existing.extend(changes);
        let text = serde_yaml::to_string(&existing).map_err(|_| "Cannot serialize preferences.")?;
        if text.len() > LIMIT {
            return Err("Preferences exceed 256 KiB.".into());
        }
        if let Ok(m) = fs::symlink_metadata(&self.path) {
            if !m.is_file() || m.nlink() != 1 || m.mode() & 0o222 == 0 {
                return Err(
                    "Preferences are linked or read-only; the original file was preserved.".into(),
                );
            }
        }
        // Published through the one private-file writer (crate::private_file): a fresh 600 temp
        // file, and the file created when there was none (never clobbering one that appeared)
        // or renamed over the one that was read.
        let publish = if self.baseline.is_some() {
            crate::private_file::Publish::Replace
        } else {
            crate::private_file::Publish::CreateOnly
        };
        let (path, baseline) = (self.path.clone(), self.baseline.clone());
        crate::private_file::write(&self.path, text.as_bytes(), publish, || {
            // Check again immediately before publication; this is normal conflict detection,
            // not a locking protocol with uncooperative external writers.
            if read(&path)? != baseline {
                return Err(
                    "Preferences changed while saving; the external version was preserved.".into(),
                );
            }
            Ok(())
        })?;
        self.baseline = Some(text);
        Ok(())
    }
}
pub fn load(path: impl AsRef<Path>) -> Result<Option<String>, String> {
    let mut files = FILES
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "Preference store unavailable")?;
    let path = path.as_ref();
    if !files.contains_key(path) {
        files.insert(path.to_owned(), PreferenceFile::open(path.to_owned())?);
    }
    Ok(files[path].baseline.clone())
}
/// What [`refresh_if`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    /// The file is as it was held.
    Same,
    /// Something else changed it and the new text was taken in.
    Changed,
    /// Something else changed it and the new text was refused: it is kept on disk untouched, and
    /// a save is refused until it is mended or put back.
    Refused,
}

/// Read the file again, when something other than this process changed it (a hand edit, the
/// installer, a restore). The held copy moves to the new text only when `ok` accepts it, so a
/// half-finished edit is never taken for the file as it was and written over by the next save.
/// Without this the held copy stays the one loaded at start: a changed file is not seen, and every
/// save is refused until the shell restarts (#1530).
pub fn refresh_if(path: impl AsRef<Path>, ok: impl Fn(&str) -> bool) -> Result<Seen, String> {
    let path = path.as_ref();
    let mut files = FILES.get_or_init(Default::default).lock().map_err(|_| "Preference store unavailable")?;
    let Some(file) = files.get_mut(path) else {
        files.insert(path.to_owned(), PreferenceFile::open(path.to_owned())?);
        return Ok(Seen::Same);
    };
    let disk = read(path)?;
    if disk == file.baseline {
        return Ok(Seen::Same);
    }
    if disk.as_deref().is_some_and(|text| !ok(text)) {
        return Ok(Seen::Refused);
    }
    file.baseline = disk;
    Ok(Seen::Changed)
}
pub fn save(path: impl AsRef<Path>, yaml: &str) -> Result<(), String> {
    let path = path.as_ref();
    let _ = load(path)?;
    FILES
        .get()
        .unwrap()
        .lock()
        .map_err(|_| "Preference store unavailable")?
        .get_mut(path)
        .unwrap()
        .save(yaml)
}

// Search and the shell guide share these names. This module also builds without the UI.
pub const WALLPAPER_WORDS: &[&str] = &["wallpaper", "desktop wallpaper", "background", "desktop background", "wallpaper picker", "background picture"];
pub const DARK_WORDS: &[&str] = &["dark", "dark mode", "dark appearance", "dark theme"];
pub const LIGHT_WORDS: &[&str] = &["light", "light mode", "light appearance", "light theme"];

const INDEX: [&str; 9] = [
    "appearance theme dark light accent color colour wallpaper background display",
    "ai intelligence provider model api endpoint routing budget usage privacy local cloud",
    "desktop workspace overview agent shortcuts keyboard windows",
    "network wifi wi-fi wireless ethernet wired ip address connection",
    "accounts sign in subscription claude codex gemini qwen xai plan login vendor",
    "privacy security incognito memory retention lock idle timeout notifications disturb dnd",
    "system about version devices packages updates monitor notifications",
    "skills extensions capabilities store installed",
    "harnesses minds assistant companion agent hermes built in initiative prepare for me research drafts first drafts meeting brief brain moments start work from my mail email inbox notices questions reminders",
];

/// The instant lane must not claim a partial word from the person's sentence
/// just because the sidebar would show a result while they were typing.
pub fn exact_categories(query: &str) -> Vec<i32> {
    // The Minds page includes ordinary phrases like “start work from my
    // mail”. A fragment like “where do I work?” isn't a Settings request.
    if matches!(query, "start" | "work" | "start work" | "from" | "my" | "me" | "for" | "prepare" | "in" | "first") {
        return vec![];
    }
    search_categories(query)
        .into_iter()
        .filter(|&id| query.split_whitespace().all(|word| INDEX[id as usize].split_whitespace().any(|w| w == word)))
        .collect()
}

pub fn setting_hint(id: i32) -> &'static str {
    [
        "Look in Settings under Appearance. I can’t point to that control yet.",
        "Look in Settings under AI & Intelligence. I can’t point to that control yet.",
        "Look in Settings under Desktop. I can’t point to that control yet.",
        "Look in Settings under Network. I can’t point to that control yet.",
        "Look in Settings under Accounts. I can’t point to that control yet.",
        "Look in Settings under Privacy & Security. I can’t point to that control yet.",
        "Look in Settings under System. I can’t point to that control yet.",
        "Look in Settings under Skills. I can’t point to that control yet.",
        "Look in Settings under Minds. I can’t point to that control yet.",
    ][id as usize]
}

/// Search the controls a person is looking for, not only category names.
pub fn search_categories(query: &str) -> Vec<i32> {
    let query = query.to_lowercase();
    if [WALLPAPER_WORDS, DARK_WORDS, LIGHT_WORDS].iter().any(|words| words.contains(&query.trim())) {
        return vec![0];
    }
    let words: Vec<_> = query.split_whitespace().collect();
    INDEX
        .iter()
        .enumerate()
        .filter(|(_, s)| words.iter().all(|word| s.contains(word)))
        .map(|(i, _)| i as i32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_found_by_the_words_on_it() {
        for words in ["mail", "Start work from my mail", "email", "prepare for me", "reminders"] {
            assert!(search_categories(words).contains(&8), "{words}");
        }
        assert!(search_categories("zzz").is_empty());
    }

    #[test]
    fn a_file_changed_from_outside_is_seen_and_then_saves_again() {
        let dir = std::env::temp_dir().join(format!("yantrik-config-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("providers.yaml");
        std::fs::write(&path, "entries: []\n").unwrap();
        assert_eq!(load(&path).unwrap().as_deref(), Some("entries: []\n"));
        assert_eq!(refresh_if(&path, |_| true), Ok(Seen::Same), "nothing changed");
        std::fs::write(&path, "entries:\n- id: a\n").unwrap();
        let refused = save(&path, "entries: []\n").unwrap_err();
        assert!(refused.starts_with("Preferences changed on disk"), "{refused}");
        std::fs::write(&path, "broken").unwrap();
        assert_eq!(refresh_if(&path, |t| t.starts_with("entries")), Ok(Seen::Refused), "a mistake is not taken for the file");
        assert!(save(&path, "entries: []
").is_err(), "and a save does not write over it");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
        std::fs::write(&path, "entries:
- id: a
").unwrap();
        assert_eq!(refresh_if(&path, |_| true), Ok(Seen::Changed), "the outside change is taken in");
        assert_eq!(load(&path).unwrap().as_deref(), Some("entries:\n- id: a\n"));
        save(&path, "entries: []\n").unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
