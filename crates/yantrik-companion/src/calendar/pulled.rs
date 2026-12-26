//! Which days of Google's calendar were pulled into this machine's, and when (#1987).
//!
//! Google's events reach the calendar service only when a calendar tool pulls them (`sync::pull`), one window at a time. A store
//! that was never filled, or was filled for other days, is not a calendar with nothing on those days, and the plain commands
//! (`yantrik-say`) must not say "yes, you are free" over it. So the pull keeps the days it covered and the instant it did, here,
//! in a small file the shell can read without the companion: `~/.local/share/yantrik/calendar-pulled.json`, beside the store
//! and not in it (the store counts every `.json` of its own folder as an event).
//!
//! Only this module reads and writes that file, and it is bounded: a regular file, 64 KB at most, 32 windows at most.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How long a pull holds: what the old cache used, and what the plain commands accept as "lately".
pub const FRESH_FOR_SECS: f64 = 1800.0;

/// The most windows kept. A pull is one window; the oldest are dropped first, and those older than [`FRESH_FOR_SECS`] never count.
const KEEP: usize = 32;

/// The most the file may hold. Anything bigger is not ours and counts as nothing pulled.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// A window that was pulled, whole days, first to last, at an instant (seconds since the epoch).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub from: String,
    pub to: String,
    pub at: f64,
}

impl Window {
    fn days(&self) -> Option<(NaiveDate, NaiveDate)> {
        Some((self.from.parse().ok()?, self.to.parse().ok()?))
    }
}

/// Whether every day of `from..=to` is inside a window that was pulled at most [`FRESH_FOR_SECS`] before `now`.
/// A window stamped in the future (a clock that was set back) is not trusted: it counts as never pulled.
pub fn covers(windows: &[Window], from: NaiveDate, to: NaiveDate, now: f64) -> bool {
    // A year and a bit is more than any window asked of: a longer range is nothing the plain commands ask.
    let Some(span) = (to - from).num_days().checked_add(1).filter(|n| (1..=MAX_DAYS).contains(n)) else { return false };
    let fresh: Vec<(NaiveDate, NaiveDate)> = windows.iter().filter(|w| lately(w, now)).filter_map(Window::days).collect();
    (0..span).all(|i| {
        let day = from + chrono::Duration::days(i);
        fresh.iter().any(|(a, b)| *a <= day && day <= *b)
    })
}

/// The longest range [`covers`] answers for.
const MAX_DAYS: i64 = 400;

/// Pulled at most [`FRESH_FOR_SECS`] ago, and not in the future beyond a little drift between clocks.
fn lately(w: &Window, now: f64) -> bool {
    w.at <= now + 60.0 && now - w.at <= FRESH_FOR_SECS
}

/// The windows after one more was pulled at `at`: the stale ones are dropped, and at most [`KEEP`] stay, the newest.
pub fn with_pulled(mut windows: Vec<Window>, from: NaiveDate, to: NaiveDate, at: f64) -> Vec<Window> {
    windows.retain(|w| lately(w, at));
    windows.push(Window { from: from.to_string(), to: to.to_string(), at });
    let surplus = windows.len().saturating_sub(KEEP);
    windows.drain(..surplus);
    windows
}

/// Whether a call for `from..=to` has to ask Google: not if those days were pulled lately, unless `force`.
pub fn needs_pull(windows: &[Window], from: NaiveDate, to: NaiveDate, now: f64, force: bool) -> bool {
    force || !covers(windows, from, to, now)
}

/// How many pages of Google's answer one pull follows.
pub const MAX_PAGES: usize = 10;

/// Every page of an answer, up to `max_pages`, and whether it was all of it: Google may send fewer events than asked for and
/// still have more (`nextPageToken`), so a window is whole only if the last page had no token. A window that is not whole is not
/// recorded as pulled. An error on any page is an error: half of a window is not handed back as if it were one.
pub fn follow_pages<T>(
    mut page: impl FnMut(Option<&str>) -> Result<(Vec<T>, Option<String>), String>,
    max_pages: usize,
) -> Result<(Vec<T>, bool), String> {
    let mut all = Vec::new();
    let mut token: Option<String> = None;
    for _ in 0..max_pages {
        let (mut got, next) = page(token.as_deref())?;
        all.append(&mut got);
        match next {
            None => return Ok((all, true)),
            Some(t) => token = Some(t),
        }
    }
    Ok((all, false))
}

/// Where the windows are kept.
pub fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".local/share/yantrik/calendar-pulled.json"))
}

/// The windows in the file: none when there is no file, or it is not ours (not a regular file, too big, not these windows).
pub fn read(path: &Path) -> Vec<Window> {
    use std::io::Read;
    // `metadata` first: a named pipe blocks whoever opens it.
    let Ok(meta) = std::fs::metadata(path) else { return Vec::new() };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Vec::new();
    }
    let mut text = String::new();
    let Ok(file) = std::fs::File::open(path) else { return Vec::new() };
    if file.take(MAX_FILE_BYTES + 1).read_to_string(&mut text).is_err() || text.len() as u64 > MAX_FILE_BYTES {
        return Vec::new();
    }
    serde_json::from_str(&text).unwrap_or_default()
}

/// Keep `windows`: written whole to a temporary file and renamed, so a reader sees the old or the new and never half.
pub fn write(path: &Path, windows: &[Window]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension(format!("tmp{}", std::process::id()));
    let text = serde_json::to_string(windows).map_err(std::io::Error::other)?;
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

/// Whether, in the file at `path`, the days `from..=to` were pulled lately. For the shell, which asks before it says "yes".
pub fn days_read(path: Option<&Path>, from: NaiveDate, to: NaiveDate, now: f64) -> bool {
    path.is_some_and(|p| covers(&read(p), from, to, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }
    fn win(from: u32, to: u32, at: f64) -> Window {
        Window { from: day(from).to_string(), to: day(to).to_string(), at }
    }
    const NOW: f64 = 1_800_000_000.0;
    const MIN: f64 = 60.0;

    /// A store that was never filled: nothing was pulled, for any day.
    #[test]
    fn nothing_pulled_covers_no_day() {
        assert!(!covers(&[], day(29), day(29), NOW));
        assert!(needs_pull(&[], day(29), day(29), NOW, false));
    }

    /// Filled for other days.
    #[test]
    fn a_pull_of_other_days_covers_not_these() {
        let w = [win(24, 24, NOW - 5.0 * MIN)];
        assert!(covers(&w, day(24), day(24), NOW));
        assert!(!covers(&w, day(29), day(29), NOW));
        assert!(!covers(&w, day(24), day(25), NOW), "one day short is a day short");
        assert!(!covers(&w, day(23), day(24), NOW));
    }

    /// Filled 31 minutes ago: stale. 29 minutes ago: lately. The edge is 30 minutes.
    #[test]
    fn a_pull_holds_for_thirty_minutes() {
        assert!(!covers(&[win(24, 30, NOW - 31.0 * MIN)], day(29), day(29), NOW), "31 minutes");
        assert!(covers(&[win(24, 30, NOW - 29.0 * MIN)], day(29), day(29), NOW), "29 minutes");
        assert!(covers(&[win(24, 30, NOW - 30.0 * MIN)], day(29), day(29), NOW), "30 minutes exactly");
        assert!(!covers(&[win(24, 30, NOW - 30.0 * MIN - 1.0)], day(29), day(29), NOW));
    }

    /// Windows add up, and each day needs one that is fresh: a stale window and a fresh one are not one window.
    #[test]
    fn two_windows_cover_the_days_between_them_if_both_are_fresh() {
        let w = [win(24, 26, NOW - 10.0 * MIN), win(27, 30, NOW - 20.0 * MIN)];
        assert!(covers(&w, day(25), day(29), NOW));
        let w = [win(24, 26, NOW - 10.0 * MIN), win(27, 30, NOW - 40.0 * MIN)];
        assert!(!covers(&w, day(25), day(29), NOW), "the second is old");
        assert!(covers(&w, day(25), day(26), NOW));
        let w = [win(24, 26, NOW - 10.0 * MIN), win(28, 30, NOW - 10.0 * MIN)];
        assert!(!covers(&w, day(25), day(29), NOW), "the 27th was never pulled");
    }

    /// A range of days that is backwards, or absurdly long, is not covered.
    #[test]
    fn a_range_that_makes_no_sense_is_not_covered() {
        let w = [win(1, 30, NOW)];
        assert!(!covers(&w, day(29), day(24), NOW));
        let far = NaiveDate::from_ymd_opt(2090, 1, 1).unwrap();
        assert!(!covers(&w, day(24), far, NOW));
    }

    /// A window from the future is a clock that was set back, not a pull.
    #[test]
    fn a_window_stamped_in_the_future_is_not_a_pull() {
        assert!(!covers(&[win(24, 30, NOW + 10.0 * MIN)], day(29), day(29), NOW));
        assert!(covers(&[win(24, 30, NOW + 5.0)], day(29), day(29), NOW), "a few seconds of drift is fine");
    }

    /// A window that is not two days is no window.
    #[test]
    fn a_window_that_cannot_be_read_covers_nothing() {
        let bad = [Window { from: "tuesday".into(), to: "2026-12-30".into(), at: NOW }];
        assert!(!covers(&bad, day(29), day(29), NOW));
        let backwards = [win(30, 24, NOW)];
        assert!(!covers(&backwards, day(29), day(29), NOW));
    }

    /// The gate of the pull: other days than the last pull's are asked of Google, the same days within 30 minutes are not, and
    /// force asks always. (The old gate was one instant for the whole store, so a pull of Tuesday kept Wednesday's from ever happening.)
    #[test]
    fn the_gate_is_by_days_not_one_instant_for_the_whole_store() {
        let w = [win(24, 24, NOW - 5.0 * MIN)];
        assert!(!needs_pull(&w, day(24), day(24), NOW, false), "same days, lately");
        assert!(needs_pull(&w, day(29), day(29), NOW, false), "other days, same minute");
        assert!(needs_pull(&w, day(24), day(24), NOW, true), "force");
        assert!(needs_pull(&[win(24, 24, NOW - 31.0 * MIN)], day(24), day(24), NOW, false), "31 minutes");
    }

    /// A pull is kept with those before it that still count, newest at most 32.
    #[test]
    fn a_pull_is_added_and_the_stale_and_the_surplus_are_dropped() {
        let old = vec![win(1, 2, NOW - 90.0 * MIN), win(24, 24, NOW - 10.0 * MIN)];
        let got = with_pulled(old, day(29), day(30), NOW);
        assert_eq!(got, vec![win(24, 24, NOW - 10.0 * MIN), win(29, 30, NOW)]);
        let many: Vec<Window> = (0..60).map(|i| win(1, 2, NOW - f64::from(i))).collect();
        let got = with_pulled(many, day(29), day(30), NOW + 1.0);
        assert_eq!(got.len(), 32);
        assert_eq!(got.last().unwrap(), &win(29, 30, NOW + 1.0), "the newest stays");
    }

    fn pages(token_of: &[Option<&str>], per_page: usize) -> impl FnMut(Option<&str>) -> Result<(Vec<usize>, Option<String>), String> {
        let tokens: Vec<Option<String>> = token_of.iter().map(|t| t.map(str::to_string)).collect();
        move |asked: Option<&str>| {
            // Page n is asked for by the token page n-1 gave.
            let n = if asked.is_none() { 0 } else { (0..tokens.len()).find(|i| tokens[*i].as_deref() == asked).map(|i| i + 1).ok_or("no such page")? };
            Ok(((n * per_page..(n + 1) * per_page).collect(), tokens[n].clone()))
        }
    }

    /// A short page with a token is not the whole window: Google had more. (A page at the limit with no token is whole.)
    #[test]
    fn a_page_with_a_token_is_not_a_whole_window_and_one_without_is() {
        let (events, whole) = follow_pages(pages(&[None], 3), MAX_PAGES).unwrap();
        assert_eq!((events.len(), whole), (3, true), "one page, no token");
        let (events, whole) = follow_pages(pages(&[Some("b"), None], 3), MAX_PAGES).unwrap();
        assert_eq!((events, whole), (vec![0, 1, 2, 3, 4, 5], true), "two pages, followed");
        let (events, whole) = follow_pages(pages(&[Some("b"), Some("c"), None], 1), MAX_PAGES).unwrap();
        assert_eq!((events.len(), whole), (3, true));
        let (events, whole) = follow_pages(pages(&[Some("b"), None], 3), 1).unwrap();
        assert_eq!((events.len(), whole), (3, false), "the first page had a token and no more were asked for");
    }

    /// Ten pages and still a token: the window is not whole, and nothing more is asked for.
    #[test]
    fn the_tenth_page_with_a_token_left_is_not_whole() {
        let mut asked = 0;
        let mut inner = pages(&[Some("a"), Some("b"), Some("c"), Some("d"), Some("e"), Some("f"), Some("g"), Some("h"), Some("i"), Some("j"), Some("k"), None], 1);
        let (events, whole) = follow_pages(|t| { asked += 1; inner(t) }, 10).unwrap();
        assert_eq!((events.len(), whole, asked), (10, false, 10));
    }

    /// An error on a later page is an error, not a short window.
    #[test]
    fn an_error_on_a_later_page_is_an_error() {
        let mut n = 0;
        let got = follow_pages(|_| { n += 1; if n == 1 { Ok((vec![1], Some("x".to_string()))) } else { Err("Google said no".to_string()) } }, MAX_PAGES);
        assert_eq!(got, Err("Google said no".to_string()));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-pulled-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What was written is read back, and the shell's question is answered from the file.
    #[test]
    fn the_file_keeps_what_the_pull_covered_for_the_shell() {
        let dir = scratch("keep");
        let file = dir.join("pulled.json");
        assert!(!days_read(Some(&file), day(29), day(29), NOW), "no file: never pulled");
        write(&file, &[win(28, 30, NOW - 3.0 * MIN)]).unwrap();
        assert_eq!(read(&file), vec![win(28, 30, NOW - 3.0 * MIN)]);
        assert!(days_read(Some(&file), day(29), day(29), NOW));
        assert!(!days_read(Some(&file), day(31), day(31), NOW), "other days");
        assert!(!days_read(Some(&file), day(29), day(29), NOW + 31.0 * MIN), "31 minutes on");
        assert!(!days_read(None, day(29), day(29), NOW), "no place to look is not a pull");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file that is not ours is never trusted: garbage, a directory, one too big, a named pipe (which would hang a read).
    #[test]
    fn a_file_that_is_not_ours_counts_as_nothing_pulled() {
        let dir = scratch("alien");
        let file = dir.join("pulled.json");
        std::fs::write(&file, "not json").unwrap();
        assert!(!days_read(Some(&file), day(29), day(29), NOW));
        std::fs::write(&file, "[{\"from\":\"x\"}]").unwrap();
        assert!(!days_read(Some(&file), day(29), day(29), NOW));
        // Too big, though every byte of it is a window that would cover.
        let one = serde_json::to_string(&win(1, 31, NOW)).unwrap();
        let big = format!("[{}]", vec![one; 2000].join(","));
        assert!(big.len() as u64 > MAX_FILE_BYTES);
        std::fs::write(&file, big).unwrap();
        assert!(!days_read(Some(&file), day(29), day(29), NOW), "over 64 KB");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(!days_read(Some(&file), day(29), day(29), NOW), "a folder");
        std::fs::remove_dir(&file).unwrap();
        #[cfg(unix)]
        {
            assert!(std::process::Command::new("mkfifo").arg(&file).status().unwrap().success());
            let (tx, rx) = std::sync::mpsc::channel();
            let f = file.clone();
            std::thread::spawn(move || {
                let _ = tx.send(days_read(Some(&f), day(29), day(29), NOW));
            });
            assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(false), "a named pipe is not read");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The write leaves no half file or temporary one beside it.
    #[test]
    fn a_write_leaves_only_the_file() {
        let dir = scratch("tidy");
        let file = dir.join("pulled.json");
        write(&file, &[win(28, 30, NOW)]).unwrap();
        write(&file, &[win(28, 31, NOW)]).unwrap();
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["pulled.json".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
