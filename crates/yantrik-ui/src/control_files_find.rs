//! `files_find {words, path?}`: names under a folder that hold all the words (#1907). Safe, read
//! only, names only (no contents), and no screen is read or moved.
//!
//! The rule for what a caller may see is `files_list`'s, asked again at every folder the walk
//! enters and never through a link:
//!
//! - **A Mind** goes only where `control_files_mind::open_verdict` lets it take Files (the home,
//!   outside its protected places), asked of the folder as spelled and of what it resolves to now,
//!   as `read_folder` does. A folder it may not list is not entered, and nothing about it is said:
//!   not its name, not a count. A protected file is left out the way `listing` leaves it out.
//! - **Nobody** is taken through a link: a link to a folder is not entered and a link to a file
//!   is not listed. Hidden names (a leading `.`) are neither entered nor listed.
//! - The walk is bounded in entries looked at, in time and in depth ([`LIMITS`]), and the answer
//!   says which bound stopped it, if one did.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};

use crate::control_files_mind as mind;

/// What a find may spend.
pub(crate) struct Limits {
    /// Answers returned.
    pub results: usize,
    /// Directory entries looked at, over every folder.
    pub looked_at: usize,
    /// Time on the disk.
    pub budget: Duration,
    /// Folders below the one named (0 is that folder alone).
    pub depth: usize,
}

pub(crate) const LIMITS: Limits = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 8 };

/// Most words, and longest word, taken.
const MAX_WORDS: usize = 8;
const MAX_WORD: usize = 64;
/// Matches kept before newest-first is chosen among them.
const KEPT: usize = 2_000;

/// The text with case, spaces, `-` and `_` taken out.
fn squash(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && *c != '-' && *c != '_').flat_map(char::to_lowercase).collect()
}

/// A file's name without its extension, squashed. A name that only starts with a dot has none.
fn stem(name: &str) -> String {
    let base = match name.rfind('.') {
        Some(at) if at > 0 => &name[..at],
        _ => name,
    };
    squash(base)
}

/// The words asked for, squashed: `words` as one text (split on spaces and commas) or a list.
pub(crate) fn words_of(args: &Value) -> Result<Vec<String>, String> {
    let raw: Vec<String> = match &args["words"] {
        Value::String(s) => s.split(|c: char| c.is_whitespace() || c == ',').map(str::to_string).collect(),
        Value::Array(list) => list.iter().filter_map(|w| w.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    let words: Vec<String> = raw.iter().map(|w| squash(w)).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return Err("give `words`: part of the file's name, like \"lighthouse trip\"".into());
    }
    if words.len() > MAX_WORDS || words.iter().any(|w| w.chars().count() > MAX_WORD) {
        return Err(format!("give at most {MAX_WORDS} words of at most {MAX_WORD} letters"));
    }
    Ok(words)
}

/// Whether `name` holds every word, in any order.
pub(crate) fn matches(name: &str, words: &[String]) -> bool {
    let stem = stem(name);
    !stem.is_empty() && words.iter().all(|w| stem.contains(w.as_str()))
}

/// Why a walk stopped before it had seen everything it could.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Time,
    Entries,
    Matches,
}

/// What a Mind may list at `dir`: the verdict of `files_list`, on the folder as given and on what
/// it resolves to now. The person lists wherever they can.
fn may_list(dir: &Path, for_mind: bool, home: &Path) -> bool {
    if !for_mind {
        return true;
    }
    let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    let Ok(real) = std::fs::canonicalize(dir) else { return false };
    mind::open_verdict(&dir.to_string_lossy(), home).is_ok() && mind::open_verdict(&real.to_string_lossy(), &real_home).is_ok()
}

/// Whether a Mind may see the file at `path`: what `files_open` asks of an entry (`entry_verdict`:
/// in the home, outside its protected places, links followed), and what `files_list` leaves out.
fn may_see(path: &Path, home: &Path) -> bool {
    !yantrik_ipc_contracts::home_paths::is_protected(path)
        && yantrik_ipc_contracts::home_paths::stat(&path.to_string_lossy(), home)["exists"] == json!(true)
}

/// `files_find`: the root is judged here, on the caller's thread, by the rule `files_list` uses, and
/// the walk runs off the UI thread so a slow mount cannot freeze the desktop.
pub(crate) fn run(args: &Value) -> Result<Value, String> {
    let words = words_of(args)?;
    let asked = args["path"].as_str().map(str::trim).unwrap_or_default();
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let root = if asked.is_empty() { "~" } else { asked };
    if root != "~" && !root.starts_with("~/") && !root.starts_with('/') {
        return Err(format!("`{root}` is not an absolute path; give it from the root or as ~/…"));
    }
    if root.split('/').any(|p| p == ".." || p == ".") {
        return Err(format!("`{root}` has `.` or `..` in it; name the folders plainly"));
    }
    let for_mind = mind::a_mind_is_calling();
    mind::may_open(root)?;
    let dir = crate::filebrowser::expand_home(root);
    crate::control_files_cursor::deferred(move || {
        let mut answer = find(&dir, &words, for_mind, &home, &LIMITS);
        answer["in"] = json!(dir.display().to_string());
        answer["words"] = json!(words);
        Ok(answer)
    })
}

/// The walk: folders breadth first from `root`, so the nearer answers are found before the bounds
/// are reached. `root` is checked by the caller, which says why it is refused.
pub(crate) fn find(root: &Path, words: &[String], for_mind: bool, home: &Path, limits: &Limits) -> Value {
    let started = Instant::now();
    let (mut looked, mut stopped, mut deeper) = (0usize, None, false);
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), 0usize)]);
    'walk: while let Some((dir, depth)) = queue.pop_front() {
        if started.elapsed() >= limits.budget {
            stopped = Some(Stop::Time);
            break;
        }
        if !may_list(&dir, for_mind, home) {
            continue;
        }
        let Ok(read) = std::fs::read_dir(&dir) else { continue };
        for entry in read.filter_map(Result::ok) {
            if looked >= limits.looked_at {
                stopped = Some(Stop::Entries);
                break 'walk;
            }
            looked += 1;
            if looked % 256 == 0 && started.elapsed() >= limits.budget {
                stopped = Some(Stop::Time);
                break 'walk;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                // A folder a Mind may not list is asked about when it is reached (`may_list`).
                if depth < limits.depth {
                    queue.push_back((path, depth + 1));
                } else {
                    deeper = true;
                }
            } else if kind.is_file() && matches(&name, words) {
                if for_mind && !may_see(&path, home) {
                    continue;
                }
                if found.len() >= KEPT {
                    stopped = Some(Stop::Matches);
                    break 'walk;
                }
                let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((modified, path));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let more = found.len() > limits.results;
    found.truncate(limits.results);
    let files: Vec<Value> = found
        .iter()
        .map(|(modified, path)| {
            let when: chrono::DateTime<chrono::Local> = (*modified).into();
            json!({ "path": path.display().to_string(), "modified": when.format("%Y-%m-%d %H:%M").to_string() })
        })
        .collect();
    let said = match stopped {
        Some(Stop::Time) => Some(format!("time: stopped after {} s", limits.budget.as_secs_f32())),
        Some(Stop::Entries) => Some(format!("entries: stopped after looking at {} entries", limits.looked_at)),
        Some(Stop::Matches) => Some(format!("matches: stopped after {KEPT} matches")),
        None => None,
    };
    let mut answer = json!({
        "found": files,
        "more": more,
        "complete": said.is_none() && !deeper,
        "looked_at": looked,
        "limits": { "results": limits.results, "entries": limits.looked_at, "seconds": limits.budget.as_secs_f32(), "depth": limits.depth },
        "newest_first": true,
    });
    if let Some(said) = said {
        answer["stopped_early"] = json!(said);
    }
    if deeper {
        answer["not_entered"] = json!(format!("folders more than {} levels down", limits.depth));
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path, age_secs: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
        let when = SystemTime::now() - Duration::from_secs(age_secs);
        std::fs::File::options().write(true).open(path).unwrap().set_modified(when).unwrap();
    }

    fn words(text: &str) -> Vec<String> {
        words_of(&json!({ "words": text })).unwrap()
    }

    fn names(answer: &Value) -> Vec<String> {
        answer["found"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string()).collect()
    }

    fn all(home: &Path, text: &str, mind: bool) -> Value {
        find(home, &words(text), mind, home, &LIMITS)
    }

    #[test]
    fn words_hold_in_any_order_ignoring_case_spaces_dashes_underscores_and_the_extension() {
        let w = words("trip lighthouse");
        for name in ["Lighthouse Trip.txt", "lighthouse-trip-2024.pdf", "the_trip_to_the_LIGHTHOUSE.odt", "lighthousetrip"] {
            assert!(matches(name, &w), "{name}");
        }
        for name in ["lighthouse.txt", "trip.txt", "photo.lighthouse"] {
            assert!(!matches(name, &w), "{name}");
        }
        assert!(!matches("notes.txt", &words("txt")), "the extension is not searched");
        assert!(words_of(&json!({})).is_err() && words_of(&json!({ "words": " - _ " })).is_err());
        assert!(words_of(&json!({ "words": "a b c d e f g h i" })).is_err());
        assert_eq!(words_of(&json!({ "words": ["Light House", "trip"] })).unwrap(), ["lighthouse", "trip"]);
    }

    #[test]
    fn newest_first_at_most_twenty_and_more_says_so() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..25u64 {
            touch(&dir.path().join(format!("d{}/lighthouse {i}.txt", i % 3)), 1000 + i * 10);
        }
        let answer = all(dir.path(), "lighthouse", true);
        let got = names(&answer);
        assert_eq!(got.len(), 20);
        assert_eq!(answer["more"], true);
        assert_eq!(got[0], "lighthouse 0.txt", "newest first");
        assert_eq!(got[19], "lighthouse 19.txt");
        assert!(answer["found"][0]["path"].as_str().unwrap().starts_with(&dir.path().display().to_string()), "the whole path");
        assert!(answer["found"][0]["modified"].as_str().unwrap().len() == 16, "{}", answer["found"][0]);
        assert_eq!(answer["complete"], true);
        let few = all(dir.path(), "lighthouse 24", true);
        assert_eq!((names(&few), few["more"].clone()), (vec!["lighthouse 24.txt".to_string()], json!(false)));
    }

    #[test]
    fn hidden_names_and_links_are_not_entered_or_listed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        touch(&dir.path().join("pics/lighthouse a.txt"), 10);
        touch(&dir.path().join(".cache/lighthouse b.txt"), 10);
        touch(&dir.path().join(".lighthouse c.txt"), 10);
        touch(&outside.path().join("lighthouse d.txt"), 10);
        touch(&outside.path().join("sub/lighthouse e.txt"), 10);
        std::os::unix::fs::symlink(outside.path(), dir.path().join("pics/out")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("lighthouse d.txt"), dir.path().join("lighthouse link.txt")).unwrap();
        for mind in [true, false] {
            assert_eq!(names(&all(dir.path(), "lighthouse", mind)), ["lighthouse a.txt"], "mind: {mind}");
        }
    }

    /// A folder a Mind may not list is not entered and leaves no trace: no name, no count.
    #[test]
    fn a_folder_the_caller_may_not_list_never_shows_up_not_even_as_a_count() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        touch(&home.join("docs/lighthouse ok.txt"), 10);
        touch(&home.join("Pictures/Screenshots/lighthouse shot.png"), 10);
        touch(&home.join("Videos/Recordings/lighthouse rec.mp4"), 10);
        let mind_saw = all(home, "lighthouse", true);
        assert_eq!(names(&mind_saw), ["lighthouse ok.txt"]);
        let said = mind_saw.to_string();
        assert!(!said.contains("Screenshots") && !said.contains("Recordings") && !said.contains("shot") && !said.contains("hidden"), "{said}");
        // A folder that is protected as a whole, found by a walk that starts above it.
        let root = home.join("docs");
        assert_eq!(names(&find(&root, &words("lighthouse"), true, home, &LIMITS)), ["lighthouse ok.txt"]);
        // Outside the home, a Mind is not let in at the root of the walk.
        let elsewhere = tempfile::tempdir().unwrap();
        touch(&elsewhere.path().join("lighthouse x.txt"), 10);
        assert!(names(&find(elsewhere.path(), &words("lighthouse"), true, home, &LIMITS)).is_empty());
        assert_eq!(names(&find(elsewhere.path(), &words("lighthouse"), false, home, &LIMITS)), ["lighthouse x.txt"]);
    }

    #[test]
    fn the_bounds_hold_and_the_answer_says_which_stopped_it() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..30 {
            touch(&dir.path().join(format!("f{i}.txt")), 10);
        }
        touch(&dir.path().join("a/b/c/lighthouse deep.txt"), 10);
        let tight = Limits { results: 20, looked_at: 10, budget: Duration::from_secs(3), depth: 8 };
        let by_entries = find(dir.path(), &words("lighthouse"), true, dir.path(), &tight);
        assert_eq!(by_entries["looked_at"], 10);
        assert_eq!(by_entries["complete"], false);
        assert!(by_entries["stopped_early"].as_str().unwrap().starts_with("entries"), "{by_entries}");
        let none = Limits { results: 20, looked_at: 20_000, budget: Duration::ZERO, depth: 8 };
        let by_time = find(dir.path(), &words("lighthouse"), true, dir.path(), &none);
        assert!(by_time["stopped_early"].as_str().unwrap().starts_with("time"), "{by_time}");
        assert_eq!(by_time["complete"], false);
        let shallow = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 1 };
        let by_depth = find(dir.path(), &words("lighthouse"), true, dir.path(), &shallow);
        assert!(names(&by_depth).is_empty() && by_depth["complete"] == false && by_depth["not_entered"].is_string(), "{by_depth}");
        assert!(by_depth.get("stopped_early").is_none());
        assert_eq!(all(dir.path(), "lighthouse", true)["complete"], true);
    }

    #[test]
    fn nothing_here_reaches_the_screen() {
        let src = include_str!("control_files_find.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        for token in ["get_current_screen", "set_current_screen", "ensure_files_screen", "invoke_", "get_file_browser", "ui."] {
            assert!(!src.contains(token), "control_files_find must not touch the screen: `{token}`");
        }
    }
}
