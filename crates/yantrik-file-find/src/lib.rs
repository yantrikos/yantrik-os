//! `files_find {words, path?}`: names under a folder that hold all the words (#1907). Safe, read
//! only, names only (no contents), and no screen is read or moved.
//!
//! The rule for what a caller may see is `files_list`'s, asked again at every folder the walk
//! enters and never through a link:
//!
//! - **A Mind** goes only where `home_paths` lets it take Files (the home, outside its protected
//!   places, [`home_paths::is_listable_folder`]), and a folder it may not list is not entered and
//!   nothing about it is said: not its name, not a count. What a Mind is told is made of what it may
//!   see only: `looked_at` counts those entries, a folder it may not list sets neither `not_entered`
//!   nor `complete`, and a protected name is judged before it is matched.
//! - **How the Mind's rule is asked, and what it costs.** The protected places are worked out once
//!   per find ([`Walk`]: where each really is, so a moved or linked place counts) and every name is
//!   judged against them in memory, whether it matches or not, so what the walk does with a protected
//!   name and an ordinary one that does not match is the same work. The full rule (`stat`: where the
//!   file really is, in the home, outside the protected places, no second name) runs only on a name
//!   that matches, before it is given. The walk's own root is judged by the full rule, as spelled and
//!   as its handle really is.
//! - Every folder is opened without following a link, and the handle that is read is the one judged.
//! - **Nobody** is taken through a link: a link to a folder is not entered and a link to a file
//!   is not listed. Hidden names (a leading `.`) are neither entered nor listed.
//! - A folder or file that could not be read or judged (unreadable, gone, swapped, a name that is
//!   not text or that begins or ends in a space, which the rule would read as another name, a file
//!   with a second name) makes `complete` false, and is not named.
//! - The walk is bounded in entries looked at, in time and in depth ([`LIMITS`]), and the answer
//!   says which bound stopped it, if one did.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{json, Value};
use yantrik_ipc_contracts::home_paths::{self, Walk};

/// What a find may spend.
pub struct Limits {
    /// Answers returned.
    pub results: usize,
    /// Directory entries looked at, over every folder.
    pub looked_at: usize,
    /// Time on the disk.
    pub budget: Duration,
    /// Folders below the one named (0 is that folder alone).
    pub depth: usize,
}

pub const LIMITS: Limits = Limits { results: 20, looked_at: 20_000, budget: Duration::from_secs(3), depth: 8 };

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
pub fn words_of(args: &Value) -> Result<Vec<String>, String> {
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
pub fn matches(name: &str, words: &[String]) -> bool {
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
    /// The caller may not list it. For the folders the walk reaches this is a surprise (the folder
    /// was judged by its name when it was found), so the answer is not complete; nothing is named.
    Refused,
    /// It could not be read or judged (unreadable, gone, a name that is not text): the answer is not
    /// complete, and the folder is not named.
    Unjudged,
}

/// The folder a handle really is, read from the handle itself (Linux: `/proc/self/fd`).
fn real_of(handle: &std::fs::File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", handle.as_raw_fd())).ok()
}

/// What a Mind may list at `dir`, by the full rule of `files_list` (`stat`: where it really is, in
/// `home`, outside the protected places, and a folder).
fn may_list(dir: &Path, home: &Path) -> bool {
    dir.to_str().is_some_and(|text| home_paths::is_listable_folder(&home_paths::stat(text, home)))
}

/// Who is judged and how: the person lists wherever they can; a Mind by the protected places of
/// this home, worked out once for the walk.
struct Judge {
    for_mind: bool,
    home: PathBuf,
    real_home: PathBuf,
    walk: Option<Walk>,
}

impl Judge {
    fn new(root: &Path, for_mind: bool, home: &Path) -> Judge {
        let real_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        Judge { for_mind, home: home.to_path_buf(), real_home, walk: for_mind.then(|| Walk::in_home(root, Some(home.to_path_buf()))) }
    }

    /// Whether `path`, an entry of a folder the walk is reading (`meta` from `symlink_metadata`),
    /// is a protected place or file, by its name and where each protected place really is. Memory
    /// and a few comparisons: no disk, whatever the name is.
    fn protected(&self, path: &Path, meta: &std::fs::Metadata) -> bool {
        self.walk.as_ref().is_none_or(|walk| walk.is_protected(path, meta))
    }

    /// The full rule for a file that matched, asked before it is given: what `files_open` asks of
    /// an entry (`entry_verdict`: in the home, outside the protected places, links followed) and
    /// what `files_list` leaves out, and that it has no second name.
    fn may_give(&self, path: &Path) -> Given {
        #[cfg(test)]
        tests::FULL_CHECKS.with(|n| n.set(n.get() + 1));
        let Some(text) = path.to_str() else { return Given::Unjudged };
        let answer = home_paths::stat(text, &self.home);
        match (&answer["exists"], answer["kind"].as_str()) {
            (Value::Bool(true), Some("file")) => Given::Yes,
            // Protected for this caller: nothing is said, as if it were not there.
            (_, _) if answer["reason"] == json!("protected") => Given::Silent,
            // A second name (`hard_link`), not allowed, gone, a link that leads nowhere, outside, or
            // not a file any more: it is not given, and the answer says it is not everything.
            _ => Given::Unjudged,
        }
    }
}

/// What the full rule said about a file that matched.
enum Given {
    Yes,
    /// Protected: left out without a trace.
    Silent,
    /// Could not be judged or is not given: left out, and the answer is not complete.
    Unjudged,
}

/// Open `dir` without following a link at its last step (the root the caller named, `depth_0`, may be
/// a link: it is judged as the folder it really is), and judge the handle that is then read, not a
/// path that may have changed since it was looked at.
///
/// For a Mind, the root passes the full rule as spelled and as its handle really is. A folder below
/// it was judged by its name when it was found (`Judge::protected`); here the handle is judged again,
/// where it really is, by the same protected places: it must be in the home and not protected. A name
/// that is not text cannot be judged and is not entered (for the person it is entered: they list
/// wherever they can).
fn open_listable(dir: &Path, depth_0: bool, judge: &Judge) -> Opened {
    use std::os::unix::fs::OpenOptionsExt;
    if judge.for_mind && depth_0 {
        if dir.to_str().is_none() {
            return Opened::Unjudged;
        }
        if !may_list(dir, &judge.home) {
            // A folder that has gone is not a refusal by the rule.
            return if std::fs::symlink_metadata(dir).is_err() { Opened::Unjudged } else { Opened::Refused };
        }
    }
    // A test's hand between the first judgement and the open: the swap this order is for.
    #[cfg(test)]
    tests::BEFORE_OPEN.with(|hook| {
        if let Some(hook) = hook.borrow().as_ref() {
            hook(dir);
        }
    });
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((if depth_0 { 0 } else { libc::O_NOFOLLOW }) | libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(dir);
    let Ok(handle) = opened else {
        // A link, or something that is not a folder, is never entered; a folder that cannot be
        // opened is a gap in the answer.
        let link_or_file = std::fs::symlink_metadata(dir).map(|m| !m.is_dir()).unwrap_or(false);
        return if link_or_file { Opened::Refused } else { Opened::Unjudged };
    };
    if judge.for_mind {
        let (Some(real), Ok(meta)) = (real_of(&handle), handle.metadata()) else { return Opened::Unjudged };
        let allowed = if depth_0 {
            may_list(&real, &judge.real_home)
        } else {
            real.starts_with(&judge.real_home) && judge.walk.as_ref().is_some_and(|walk| !walk.is_protected(&real, &meta))
        };
        if !allowed {
            return Opened::Refused;
        }
    }
    Opened::Handle(handle)
}

/// A validated find: the folder to walk and the words.
pub struct Plan {
    pub dir: PathBuf,
    pub words: Vec<String>,
}

/// The arguments of a find, validated. `judge_root` is the caller's rule for the folder as given
/// (for a Mind: the home, outside its protected places, links followed; it says why in its own
/// words); it is asked after the form is checked and before anything is read.
pub fn plan(args: &Value, home: &Path, judge_root: impl FnOnce(&str) -> Result<(), String>) -> Result<Plan, String> {
    let words = words_of(args)?;
    let asked = args["path"].as_str().map(str::trim).unwrap_or_default();
    let root = if asked.is_empty() { "~" } else { asked };
    if root != "~" && !root.starts_with("~/") && !root.starts_with('/') {
        return Err(format!("`{root}` is not an absolute path; give it from the root or as ~/…"));
    }
    if root.split('/').any(|p| p == ".." || p == ".") {
        return Err(format!("`{root}` has `.` or `..` in it; name the folders plainly"));
    }
    judge_root(root)?;
    let dir = match root.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if root == "~" => home.to_path_buf(),
        None => PathBuf::from(root),
    };
    Ok(Plan { dir, words })
}

/// The answer for a plan: the walk and what it was asked.
pub fn answer(plan: &Plan, for_mind: bool, home: &Path, limits: &Limits) -> Value {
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
pub fn find(root: &Path, words: &[String], for_mind: bool, home: &Path, limits: &Limits) -> Value {
    let started = Instant::now();
    let judge = Judge::new(root, for_mind, home);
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
        let handle = match open_listable(&dir, depth == 0, &judge) {
            Opened::Handle(h) => h,
            // Both are surprises for a folder the walk got to by listing its parent: say it is not
            // everything, without saying which.
            Opened::Refused | Opened::Unjudged => {
                gaps = true;
                continue;
            }
        };
        #[cfg(test)]
        tests::AFTER_OPEN.with(|hook| {
            if let Some(hook) = hook.borrow().as_ref() {
                hook(&dir);
            }
        });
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
            let path = dir.join(&name);
            let Ok(kind) = entry.file_type() else {
                // Unknown what it is: it cannot be judged, so it is not given, and it is a gap.
                if !for_mind {
                    looked += 1;
                }
                gaps = true;
                continue;
            };
            let skipped = shown.starts_with('.') || kind.is_symlink();
            if for_mind {
                // Hidden names and links are no one's: not counted, not judged, no trace.
                if skipped {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    gaps = true;
                    continue;
                };
                // Protection before the name is matched, and before it is counted: a protected
                // name costs what any other name that does not match costs, and adds nothing.
                if judge.protected(&path, &meta) {
                    continue;
                }
                // The rule reads a path as text and trims it: a name that is not text, or that
                // begins or ends in a space, would be judged as another name. Not entered, not
                // given, and the answer is not complete.
                if path.to_str().is_none() || shown.trim() != shown {
                    gaps = true;
                    continue;
                }
                looked += 1;
            } else {
                looked += 1;
                if skipped {
                    continue;
                }
            }
            if kind.is_dir() {
                if depth < limits.depth {
                    queue.push_back((path, depth + 1));
                } else {
                    deeper = true;
                }
            } else if kind.is_file() && matches(&shown, words) {
                if for_mind {
                    // The full rule, only for a name that matched, before it is given.
                    if started.elapsed() >= limits.budget {
                        stopped = Some(Stop::Time);
                        break 'walk;
                    }
                    match judge.may_give(&path) {
                        Given::Yes => {}
                        Given::Silent => continue,
                        Given::Unjudged => {
                            gaps = true;
                            continue;
                        }
                    }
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
        answer["not_read"] = json!("some folders or files could not be read, so this may not be everything");
    }
    answer
}

#[cfg(test)]
mod tests;
