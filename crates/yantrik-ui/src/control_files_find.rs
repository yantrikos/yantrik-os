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
//!   What a Mind is told is made of what it may see only: `looked_at` counts those entries, a folder
//!   it may not list sets neither `not_entered` nor `complete`, and a protected name is judged before
//!   it is matched. A folder that could not be read or judged makes `complete` false, unnamed.
//! - Every folder is opened without following a link, and the handle that is read is the one judged.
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

/// What opening a folder came to.
enum Opened {
    /// The handle to read, and the folder it really is.
    Handle(std::fs::File),
    /// The caller may not list it: nothing is said of it, not even that a count was skipped.
    Refused,
    /// The caller may list it by the rule, but it could not be read or judged (unreadable, gone,
    /// a name that is not text): the answer is not complete, and the folder is not named.
    Unjudged,
}

/// The folder a handle really is, read from the handle itself (Linux: `/proc/self/fd`).
fn real_of(handle: &std::fs::File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", handle.as_raw_fd())).ok()
}

/// What a Mind may list at `dir` as spelled: the verdict of `files_list`. The person lists wherever
/// they can.
fn spelled_may_list(dir: &Path, home: &Path) -> bool {
    mind::open_verdict(&dir.to_string_lossy(), home).is_ok()
}

/// What a Mind may list at the folder a handle really is, links already followed by the kernel.
fn handle_may_list(real: &Path, home: &Path) -> bool {
    let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    mind::open_verdict(&real.to_string_lossy(), &real_home).is_ok()
}

/// Open `dir` without following a link at its last step (the root the caller named, `follow_last`,
/// may be a link: it is judged as the folder it really is), and judge the handle that is then read,
/// not a path that may have changed since it was looked at. For a Mind both the folder as spelled
/// and the folder the handle is must pass; a name that is not text cannot be judged and is not
/// entered (for the person it is entered: they list wherever they can).
fn open_listable(dir: &Path, follow_last: bool, for_mind: bool, home: &Path) -> Opened {
    use std::os::unix::fs::OpenOptionsExt;
    let text = dir.to_str().is_some();
    if for_mind && text && !spelled_may_list(dir, home) {
        // A folder that has gone is not a refusal by the rule.
        return if std::fs::symlink_metadata(dir).is_err() { Opened::Unjudged } else { Opened::Refused };
    }
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((if follow_last { 0 } else { libc::O_NOFOLLOW }) | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(dir);
    let Ok(handle) = opened else {
        // A link, or something that is not a folder, is never entered and is not an error; a folder
        // that cannot be opened is a gap in the answer.
        let link_or_file = std::fs::symlink_metadata(dir).map(|m| !m.is_dir()).unwrap_or(false);
        return if link_or_file { Opened::Refused } else { Opened::Unjudged };
    };
    if for_mind {
        if !text {
            return Opened::Unjudged;
        }
        match real_of(&handle) {
            Some(real) if handle_may_list(&real, home) => {}
            Some(_) => return Opened::Refused,
            None => return Opened::Unjudged,
        }
    }
    Opened::Handle(handle)
}

/// Whether a Mind may see the file at `path`: what `files_open` asks of an entry (`entry_verdict`:
/// in the home, outside its protected places, links followed), and what `files_list` leaves out.
fn may_see(path: &Path, home: &Path) -> bool {
    !yantrik_ipc_contracts::home_paths::is_protected(path)
        && yantrik_ipc_contracts::home_paths::stat(&path.to_string_lossy(), home)["exists"] == json!(true)
}

/// A validated find: the folder to walk and the words.
pub(crate) struct Plan {
    pub dir: PathBuf,
    pub words: Vec<String>,
}

/// The caller's side of `files_find`, with the caller given: the arguments, then the root judged by
/// the rule `files_list` uses (for a Mind: the home, outside its protected places, links followed).
pub(crate) fn plan(args: &Value, for_mind: bool, home: &Path) -> Result<Plan, String> {
    let words = words_of(args)?;
    let asked = args["path"].as_str().map(str::trim).unwrap_or_default();
    let root = if asked.is_empty() { "~" } else { asked };
    if root != "~" && !root.starts_with("~/") && !root.starts_with('/') {
        return Err(format!("`{root}` is not an absolute path; give it from the root or as ~/…"));
    }
    if root.split('/').any(|p| p == ".." || p == ".") {
        return Err(format!("`{root}` has `.` or `..` in it; name the folders plainly"));
    }
    if for_mind {
        mind::open_verdict(root, home)?;
    }
    let dir = match root.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if root == "~" => home.to_path_buf(),
        None => PathBuf::from(root),
    };
    Ok(Plan { dir, words })
}

/// `files_find`: the root is judged here, on the caller's thread, and the walk runs off the UI
/// thread so a slow mount cannot freeze the desktop.
pub(crate) fn run(args: &Value) -> Result<Value, String> {
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let for_mind = mind::a_mind_is_calling();
    let plan = plan(args, for_mind, &home)?;
    crate::control_files_cursor::deferred(move || Ok(answer(&plan, for_mind, &home, &LIMITS)))
}

/// The answer for a plan: the walk and what it was asked.
pub(crate) fn answer(plan: &Plan, for_mind: bool, home: &Path, limits: &Limits) -> Value {
    let mut answer = find(&plan.dir, &plan.words, for_mind, home, limits);
    answer["in"] = json!(plan.dir.display().to_string());
    answer["words"] = json!(plan.words);
    answer
}

/// The walk: folders breadth first from `root`, so the nearer answers are found before the bounds
/// are reached. `root` is checked by the caller, which says why it is refused.
///
/// For a Mind nothing the rule hides is counted or flagged: `looked_at` counts only entries it may
/// see, a folder it may not list sets neither `not_entered` nor `complete`, and a protected name is
/// judged before it is matched, so what the walk does and how long it takes do not depend on it.
/// Hidden names and links are skipped for everyone and, for a Mind, are not counted either.
pub(crate) fn find(root: &Path, words: &[String], for_mind: bool, home: &Path, limits: &Limits) -> Value {
    let started = Instant::now();
    // `looked` is what is reported; `work` bounds the real effort, so a folder of hidden or
    // protected names cannot keep the walk busy past the same bound.
    let (mut looked, mut work, mut stopped, mut deeper, mut gaps) = (0usize, 0usize, None, false, false);
    let work_limit = limits.looked_at.saturating_mul(4);
    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut queue = std::collections::VecDeque::from([(root.to_path_buf(), 0usize)]);
    'walk: while let Some((dir, depth)) = queue.pop_front() {
        if started.elapsed() >= limits.budget {
            stopped = Some(Stop::Time);
            break;
        }
        let handle = match open_listable(&dir, depth == 0, for_mind, home) {
            Opened::Handle(h) => h,
            Opened::Refused => continue,
            Opened::Unjudged => {
                gaps = true;
                continue;
            }
        };
        // The handle is what is read: its entries are named relative to the folder as spelled.
        let Ok(read) = std::fs::read_dir(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&handle))) else {
            gaps = true;
            continue;
        };
        for entry in read {
            let Ok(entry) = entry else {
                gaps = true;
                continue;
            };
            if looked >= limits.looked_at || work >= work_limit {
                stopped = Some(Stop::Entries);
                break 'walk;
            }
            work += 1;
            if work % 256 == 0 && started.elapsed() >= limits.budget {
                stopped = Some(Stop::Time);
                break 'walk;
            }
            let name = entry.file_name();
            let shown = name.to_string_lossy();
            let hidden = shown.starts_with('.');
            let path = dir.join(&name);
            let Ok(kind) = entry.file_type() else {
                // Unknown what it is: for a Mind that may be a hidden thing, so no trace.
                if !for_mind {
                    looked += 1;
                    gaps = true;
                }
                continue;
            };
            let skipped = hidden || kind.is_symlink();
            // A Mind: protection first, before the name is matched; and only what it may see counts.
            // A name that is not text cannot be judged by the rule (it is a lossy string there): it
            // is no protected place, so it is neither refused nor shown, and the answer has a gap.
            if for_mind && !skipped && path.to_str().is_none() {
                gaps = true;
                if !kind.is_dir() {
                    continue;
                }
            }
            let visible = !for_mind
                || (!skipped
                    && if path.to_str().is_none() {
                        kind.is_dir()
                    } else if kind.is_dir() {
                        spelled_may_list(&path, home)
                    } else {
                        may_see(&path, home)
                    });
            if !visible {
                continue;
            }
            looked += 1;
            if skipped {
                continue;
            }
            if kind.is_dir() {
                // A Mind's folder was judged above, before it was counted, so `deeper` is only ever
                // set for one it may list; it is judged again, by handle, when it is reached.
                if depth < limits.depth {
                    queue.push_back((path, depth + 1));
                } else {
                    deeper = true;
                }
            } else if kind.is_file() && matches(&shown, words) {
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
        "complete": said.is_none() && !deeper && !gaps,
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
    if gaps {
        // Not which folder: that is the point of leaving it out.
        answer["not_read"] = json!("some folders could not be read, so this may not be everything");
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

    fn mind_home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        touch(&home.join("docs/lighthouse ok.txt"), 10);
        touch(&home.join("docs/other.txt"), 10);
        dir
    }

    /// What a Mind is told is made only of what it may see: a dotfile, a link, a protected file and
    /// a protected folder add nothing to `looked_at`, and their absence is the same answer.
    #[test]
    fn a_mind_counts_only_what_it_may_see_so_nothing_can_be_subtracted() {
        let plain = mind_home();
        let busy = mind_home();
        let (h, outside) = (busy.path(), tempfile::tempdir().unwrap());
        touch(&h.join(".hidden"), 10);
        touch(&h.join(".lighthouse secret.txt"), 10);
        touch(&h.join("docs/.dot"), 10);
        touch(&h.join(".ssh/id_rsa"), 10);
        touch(&h.join("Pictures/Screenshots/lighthouse shot.png"), 10);
        touch(&h.join("Videos/Recordings/rec.mp4"), 10);
        touch(&outside.path().join("lighthouse out.txt"), 10);
        std::os::unix::fs::symlink(outside.path(), h.join("link to a folder")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("lighthouse out.txt"), h.join("link to a file.txt")).unwrap();
        let (a, b) = (all(plain.path(), "lighthouse", true), all(h, "lighthouse", true));
        // Pictures and Videos are real folders a Mind may list (only their protected places are not),
        // so they are the two entries that differ; everything else is not counted.
        let extra = b["looked_at"].as_u64().unwrap() - a["looked_at"].as_u64().unwrap();
        assert_eq!(extra, 2, "{a} {b}");
        assert_eq!(names(&a), names(&b));
        let said = b.to_string();
        for leak in ["Screenshots", "Recordings", ".ssh", ".hidden", ".dot", "secret", "link to", "out.txt", "id_rsa"] {
            assert!(!said.contains(leak), "{leak}: {said}");
        }
        // What the person is shown is not limited this way, and the dotfiles are still not listed.
        let theirs = names(&all(h, "lighthouse", false));
        assert!(theirs.contains(&"lighthouse shot.png".to_string()) && !theirs.iter().any(|n| n.contains("secret")), "{theirs:?}");
    }

    /// The exact count: a directory of only things a Mind may not see counts as nothing at all.
    #[test]
    fn a_folder_of_unseen_names_is_counted_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("docs/lighthouse a.txt"), 10);
        for i in 0..10 {
            touch(&h.join(format!(".hidden{i}")), 10);
        }
        std::fs::create_dir_all(h.join("Pictures/Screenshots")).unwrap();
        let tight = Limits { results: 20, looked_at: 5, budget: Duration::from_secs(3), depth: 8 };
        let answer = find(h, &words("lighthouse"), true, h, &tight);
        // `docs` and `Pictures`; then `lighthouse a.txt`: three entries, below the bound of five.
        assert_eq!(answer["looked_at"], 3, "{answer}");
        assert_eq!(answer["complete"], true, "{answer}");
        assert!(answer.get("stopped_early").is_none(), "{answer}");
        assert_eq!(names(&answer), ["lighthouse a.txt"]);
        // Past four times the bound of work the walk still stops, and says the bound, not a count.
        for i in 10..60 {
            touch(&h.join(format!(".hidden{i}")), 10);
        }
        let busy = find(h, &words("lighthouse"), true, h, &tight);
        assert!(busy["stopped_early"].as_str().unwrap().starts_with("entries: stopped after looking at 5 entries"), "{busy}");
        assert!(busy["looked_at"].as_u64().unwrap() <= 3, "{busy}");
    }

    /// At the depth limit, a folder the Mind may not list sets neither `not_entered` nor
    /// `complete`; one it may list does.
    #[test]
    fn at_the_depth_limit_a_folder_a_mind_may_not_list_leaves_no_trace() {
        let shallow = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 0 };
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("lighthouse top.txt"), 10);
        std::fs::create_dir_all(h.join("Pictures/Screenshots")).unwrap();
        std::fs::create_dir_all(h.join(".ssh")).unwrap();
        // Depth 0 reads `h` alone: `Pictures` is a folder a Mind may list (deeper), Screenshots is below it.
        let a = find(h, &words("lighthouse"), true, h, &shallow);
        assert_eq!((a["complete"].clone(), a["not_entered"].is_string()), (json!(false), true), "{a}");
        let only_protected = tempfile::tempdir().unwrap();
        let p = only_protected.path();
        touch(&p.join("lighthouse top.txt"), 10);
        std::fs::create_dir_all(p.join(".ssh")).unwrap();
        std::fs::create_dir_all(p.join(".config/labwc")).unwrap();
        let b = find(p, &words("lighthouse"), true, p, &shallow);
        assert_eq!(b["complete"], true, "{b}");
        assert!(b.get("not_entered").is_none(), "{b}");
        // The protected place by name, as a folder at the limit.
        let protected = tempfile::tempdir().unwrap();
        let q = protected.path();
        touch(&q.join("lighthouse top.txt"), 10);
        std::fs::create_dir_all(q.join("Pictures/Screenshots")).unwrap();
        let c = find(&q.join("Pictures"), &words("lighthouse"), true, q, &Limits { depth: 0, ..LIMITS });
        assert_eq!(c["complete"], true, "{c}");
        assert!(c.get("not_entered").is_none(), "{c}");
        // The person is told of every folder not entered.
        let d = find(h, &words("lighthouse"), false, h, &shallow);
        assert!(d["not_entered"].is_string(), "{d}");
    }

    /// A folder a Mind may list but that cannot be read is a gap in the answer, said without a name.
    #[test]
    fn an_unreadable_or_oddly_named_folder_makes_the_answer_incomplete_without_naming_it() {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("docs/lighthouse a.txt"), 10);
        let sealed = h.join("sealed");
        std::fs::create_dir_all(&sealed).unwrap();
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = std::fs::read_dir(&sealed).is_ok(); // running as root
        let a = find(h, &words("lighthouse"), true, h, &LIMITS);
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            assert_eq!(a["complete"], false, "{a}");
            assert!(!a.to_string().contains("sealed"), "{a}");
        }
        // A folder whose name is not text cannot be judged by the rule, so it is not entered.
        let odd = h.join(std::ffi::OsStr::from_bytes(b"odd\xff"));
        std::fs::create_dir_all(&odd).unwrap();
        std::fs::write(odd.join("lighthouse x.txt"), "x").unwrap();
        let b = find(h, &words("lighthouse"), true, h, &LIMITS);
        assert_eq!(b["complete"], false, "{b}");
        assert_eq!(names(&b), ["lighthouse a.txt"], "{b}");
        assert!(b["not_read"].is_string() && !b.to_string().contains("odd"), "{b}");
        // A folder that was there when listed and has gone by the time it is opened is a gap, too.
        for mind in [true, false] {
            let gone = find(&h.join("vanished"), &words("lighthouse"), mind, h, &LIMITS);
            assert_eq!((gone["complete"].clone(), gone["not_read"].is_string()), (json!(false), true), "mind: {mind} {gone}");
            assert!(matches!(open_listable(&h.join("vanished"), false, mind, h), Opened::Unjudged), "mind: {mind}");
        }
        // The person lists wherever they can, an odd name too.
        assert_eq!(find(h, &words("lighthouse"), false, h, &LIMITS)["found"].as_array().unwrap().len(), 2);
    }

    /// A folder is opened without following a link, and the handle that is read is the one judged.
    #[test]
    fn a_folder_is_opened_without_following_a_link_and_the_handle_is_judged() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let outside = tempfile::tempdir().unwrap();
        touch(&h.join("docs/lighthouse a.txt"), 10);
        touch(&outside.path().join("lighthouse b.txt"), 10);
        std::os::unix::fs::symlink(outside.path(), h.join("out")).unwrap();
        for mind in [true, false] {
            assert!(matches!(open_listable(&h.join("out"), false, mind, h), Opened::Refused), "a link is never entered (mind: {mind})");
            assert!(matches!(open_listable(&h.join("docs"), false, mind, h), Opened::Handle(_)));
            assert!(matches!(open_listable(&h.join("docs/lighthouse a.txt"), false, mind, h), Opened::Refused), "not a folder");
        }
        // The root the caller named may be a link; for a Mind it is judged as the folder it is.
        assert!(matches!(open_listable(&h.join("out"), true, false, h), Opened::Handle(_)));
        assert!(matches!(open_listable(&h.join("out"), true, true, h), Opened::Refused), "a link out of the home, by its handle");
        // The handle's own folder is what is judged: the same folder is let in under one home and
        // refused under another.
        let handle = std::fs::File::open(h.join("docs")).unwrap();
        let real = real_of(&handle).unwrap();
        assert_eq!(real, std::fs::canonicalize(h.join("docs")).unwrap());
        assert!(handle_may_list(&real, h));
        assert!(!handle_may_list(&real, outside.path()));
        assert!(!spelled_may_list(&h.join("docs"), outside.path()));
        // A link named as a protected place is refused by its name even if it leads somewhere allowed.
        std::fs::create_dir_all(h.join("Pictures")).unwrap();
        std::os::unix::fs::symlink(h.join("docs"), h.join("Pictures/Screenshots")).unwrap();
        assert!(!spelled_may_list(&h.join("Pictures/Screenshots"), h));
        assert!(matches!(open_listable(&h.join("Pictures/Screenshots"), true, true, h), Opened::Refused), "by its spelling, though its handle is allowed");
        assert!(names(&find(&h.join("Pictures/Screenshots"), &words("lighthouse"), true, h, &LIMITS)).is_empty());
        assert_eq!(names(&find(&h.join("Pictures/Screenshots"), &words("lighthouse"), false, h, &LIMITS)), ["lighthouse a.txt"]);
        // The walk judges by handle: the source of `find` asks `open_listable`, never a bare path.
        let src = include_str!("control_files_find.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(src.contains("open_listable(&dir, depth == 0, for_mind, home)"));
        let open_at = src.find("fn open_listable").unwrap();
        let body = &src[open_at..src[open_at..].find("\n}\n").unwrap() + open_at];
        assert!(body.contains("handle_may_list(&real, home)") && body.contains("spelled_may_list(dir, home)"), "both are asked of a Mind");
        assert!(body.contains("O_NOFOLLOW") && body.contains("O_DIRECTORY"));
    }

    /// A protected name is judged before it is matched: the walk does the same thing for a protected
    /// file that matches and one that does not, and neither is counted.
    #[test]
    fn protection_is_judged_before_the_name_is_matched() {
        let src = include_str!("control_files_find.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        let walk = &src[src.find("pub(crate) fn find(").unwrap()..];
        let visible = walk.find("let visible").expect("let visible");
        let matched = walk.find("matches(&shown, words)").expect("matches");
        let counted = walk.find("looked += 1;\n            if skipped").expect("counted");
        assert!(visible < counted && counted < matched, "protection, then the count, then the match");
        // The behaviour: a protected file whose name matches adds nothing and is never listed.
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        touch(&h.join("lighthouse ok.txt"), 10);
        std::fs::write(h.join("id_rsa"), "k").unwrap();
        let plain = tempfile::tempdir().unwrap();
        touch(&plain.path().join("lighthouse ok.txt"), 10);
        // The file is there and matches, and the Mind's answer is the answer for a home without it.
        let (asked, without) = (find(h, &words("id_rsa"), true, h, &LIMITS), find(plain.path(), &words("id_rsa"), true, plain.path(), &LIMITS));
        assert!(names(&asked).is_empty(), "{asked}");
        assert_eq!(asked["looked_at"], without["looked_at"], "a protected file is not counted: {asked} {without}");
        assert!(!asked.to_string().contains("id_rsa\""), "{asked}");
        // The person's own find shows it: it is theirs.
        assert_eq!(names(&find(h, &words("id_rsa"), false, h, &LIMITS)), ["id_rsa"]);
    }

    /// `files_find` as a Mind, whole: the root is judged by the rule `files_list` uses, and the answer
    /// carries nothing the rule hides.
    #[test]
    fn find_as_a_mind_judges_the_root_and_hides_what_the_rule_hides() {
        let dir = tempfile::tempdir().unwrap();
        let h = dir.path();
        let outside = tempfile::tempdir().unwrap();
        touch(&h.join("docs/lighthouse ok.txt"), 10);
        touch(&h.join("Pictures/Screenshots/lighthouse shot.png"), 10);
        touch(&h.join(".ssh/lighthouse key"), 10);
        touch(&outside.path().join("lighthouse out.txt"), 10);
        std::os::unix::fs::symlink(outside.path(), h.join("out")).unwrap();
        let args = |path: &str| json!({ "words": "lighthouse", "path": path });
        let at = |path: &str, mind: bool| plan(&args(path), mind, h).map(|p| answer(&p, mind, h, &LIMITS));
        let home_s = h.display().to_string();
        // Roots a Mind is refused, each by the rule, none by luck.
        for root in [
            outside.path().display().to_string(),
            "/etc".to_string(),
            format!("{home_s}/Pictures/Screenshots"),
            format!("{home_s}/.ssh"),
            format!("{home_s}/out"),
            format!("{home_s}/nothing-here"),
            format!("{home_s}/docs/lighthouse ok.txt"),
            "~/../x".to_string(),
            "relative/dir".to_string(),
        ] {
            assert!(at(&root, true).is_err(), "a Mind is refused {root}");
        }
        // The person goes where they can, but not through `..` or a relative path.
        assert!(at(&outside.path().display().to_string(), false).is_ok());
        assert!(at("~/../x", false).is_err() && at("relative/dir", false).is_err());
        // The default root is the home, and the answer says where, what for, and nothing else.
        let ok = plan(&json!({ "words": "lighthouse trip, ok" }), true, h).map(|p| answer(&p, true, h, &LIMITS)).unwrap();
        assert_eq!(ok["in"], json!(home_s));
        assert_eq!(ok["words"], json!(["lighthouse", "trip", "ok"]));
        let from_docs = at("~/docs", true).unwrap();
        assert_eq!(names(&from_docs), ["lighthouse ok.txt"]);
        assert_eq!(from_docs["in"], json!(format!("{home_s}/docs")));
        // Over the home: only what it may see, and no sign of the rest.
        let all_of_it = at("~", true).unwrap();
        assert_eq!(names(&all_of_it), ["lighthouse ok.txt"]);
        for leak in ["Screenshots", ".ssh", "shot", "out.txt", "/out"] {
            assert!(!all_of_it.to_string().contains(leak), "{leak}: {all_of_it}");
        }
        // The person's own find lists the screenshot too (it is theirs), and still not hidden names.
        let theirs = at("~", false).unwrap();
        assert_eq!(names(&theirs).len(), 2, "{theirs}");
        // `run` asks who is calling, and gives that answer to both the judging and the walk.
        let src = include_str!("control_files_find.rs");
        let run = &src[src.find("pub(crate) fn run(").unwrap()..src.find("/// The answer for a plan").unwrap()];
        assert!(run.contains("let for_mind = mind::a_mind_is_calling();"), "{run}");
        assert!(run.contains("plan(args, for_mind, &home)") && run.contains("answer(&plan, for_mind, &home, &LIMITS)"), "{run}");
        assert!(!run.contains("false"), "for_mind is never forced: {run}");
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
