//! A download that crawls is dropped, so that its program fetches the rest on a new connection (#2161).
//!
//! Seen on test machines: of 18 downloads of one file from GitHub's file servers, 3 ran at 20 to 40 KB/s to
//! their end and the others at over 20 MB/s. A slow connection stays slow for its whole life and a new one is
//! nearly always fast. Hermes's setup fetches 300 MB over eight connections a file, keeps what it has when a
//! connection breaks and asks for the rest again; it never breaks one itself, so its setup ran into its limit
//! of 25 minutes with 115 of 120 MB there.
//!
//! What crawls is told from a line that is slow by other downloads: only when one of them was at least
//! [`Pace::fast`] within [`LATELY`]. On a line that is slow for everything nothing is ever dropped. And only
//! [`MOST_IN_A_ROW`] times without a fast second in between, one less than the attempts Hermes makes, so a
//! line that has just become slow still ends in a slow download, not in none.
//!
//! Only servers that hand out files ([`hands_out_files`]). The answer of a model comes slowly for minutes and
//! is no download.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long ago another download may have been fast.
const LATELY: Duration = Duration::from_secs(600);
/// Seconds looked at.
const WINDOW: usize = 20;
/// In this many of them something came: a connection kept open for later is quiet, not crawling.
const BUSY: usize = 15;
const MOST_IN_A_ROW: u32 = 3;

/// Whether `host` hands out files, by its name.
pub fn hands_out_files(host: &str) -> bool {
    const NAMES: [&str; 9] = [
        "release-assets.githubusercontent.com",
        "objects.githubusercontent.com",
        "raw.githubusercontent.com",
        "codeload.github.com",
        "files.pythonhosted.org",
        "nodejs.org",
        "registry.npmjs.org",
        "cdn.playwright.dev",
        "hermes-assets.nousresearch.com",
    ];
    // A model's files (huggingface.co itself answers with a redirect to one of these).
    const UNDER: [&str; 2] = [".cdn.hf.co", ".xethub.hf.co"];
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    NAMES.contains(&host.as_str()) || UNDER.iter().any(|u| host.ends_with(u))
}

/// Bytes a second that are a crawl, and that show the line to be fast; and how long a "second" is (shorter in a test).
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    pub slow: u64,
    pub fast: u64,
    pub second: Duration,
}

impl Pace {
    /// Eight times apart, because eight connections share the line.
    pub const REAL: Pace = Pace { slow: 50_000, fast: 400_000, second: Duration::from_secs(1) };
}

#[derive(Default)]
struct Line {
    fast: Option<Instant>,
    dropped: u32,
}

/// What the downloads of this machine know of its line, together.
pub struct Downloads {
    pub pace: Pace,
    line: Mutex<Line>,
}

impl Downloads {
    pub fn new(pace: Pace) -> Self {
        Self { pace, line: Mutex::default() }
    }

    fn was_fast(&self, now: Instant) {
        if let Ok(mut line) = self.line.lock() {
            *line = Line { fast: Some(now), dropped: 0 };
        }
    }

    /// Whether one that crawls may be dropped now, and counts it.
    fn drop_one(&self, now: Instant) -> bool {
        let Ok(mut line) = self.line.lock() else { return false };
        let lately = line.fast.is_some_and(|at| now.saturating_duration_since(at) < LATELY);
        let may = lately && line.dropped < MOST_IN_A_ROW;
        line.dropped += u32::from(may);
        may
    }
}

/// One download, second by second.
#[derive(Default)]
pub struct Meter {
    seconds: VecDeque<u64>,
}

impl Meter {
    /// A second is over in which `came` bytes came from the server. `held`: the program did not take them as fast as
    /// they came, so the server is not the slow one. True when this connection is to be dropped.
    pub fn second(&mut self, came: u64, held: bool, downloads: &Downloads, now: Instant) -> bool {
        if came >= downloads.pace.fast {
            downloads.was_fast(now);
        }
        if held {
            self.seconds.clear();
            return false;
        }
        self.seconds.push_back(came);
        if self.seconds.len() > WINDOW {
            self.seconds.pop_front();
        }
        self.seconds.len() == WINDOW
            && self.seconds.iter().filter(|came| **came > 0).count() >= BUSY
            && self.seconds.iter().sum::<u64>() < downloads.pace.slow * WINDOW as u64
            && downloads.drop_one(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After how many seconds a download that gets `came(second)` bytes is dropped, of `most`.
    fn dropped_after(d: &Downloads, start: Instant, most: u64, came: impl Fn(u64) -> (u64, bool)) -> Option<u64> {
        let mut meter = Meter::default();
        (1..=most).find(|s| {
            let (bytes, held) = came(*s);
            meter.second(bytes, held, d, start + Duration::from_secs(*s))
        })
    }

    fn on_a_fast_line(now: Instant) -> Downloads {
        let d = Downloads::new(Pace::REAL);
        d.was_fast(now);
        d
    }

    #[test]
    fn a_crawl_beside_fast_downloads_is_dropped_after_twenty_seconds() {
        let now = Instant::now();
        let d = Downloads::new(Pace::REAL);
        // Another connection is fast for one second, as seven of eight were.
        assert!(!Meter::default().second(5_000_000, false, &d, now));
        assert_eq!(dropped_after(&d, now, 60, |_| (30_000, false)), Some(20));
    }

    #[test]
    fn on_a_line_that_is_slow_for_everything_nothing_is_dropped() {
        let now = Instant::now();
        assert_eq!(dropped_after(&Downloads::new(Pace::REAL), now, 3600, |_| (30_000, false)), None);
        // It was fast, but more than ten minutes ago.
        let d = on_a_fast_line(now);
        assert_eq!(dropped_after(&d, now + LATELY, 3600, |_| (30_000, false)), None);
    }

    #[test]
    fn a_line_that_has_just_become_slow_is_left_alone_after_three() {
        let now = Instant::now();
        let d = on_a_fast_line(now);
        for _ in 0..3 {
            assert_eq!(dropped_after(&d, now, 60, |_| (30_000, false)), Some(20));
        }
        assert_eq!(dropped_after(&d, now, 500, |_| (30_000, false)), None, "the fourth goes on, slowly");
        // A fast second, and it is a crawl again.
        d.was_fast(now);
        assert_eq!(dropped_after(&d, now, 60, |_| (30_000, false)), Some(20));
    }

    #[test]
    fn what_is_quiet_or_held_back_by_its_program_is_no_crawl() {
        let now = Instant::now();
        let d = on_a_fast_line(now);
        // Kept open after a small file.
        assert_eq!(dropped_after(&d, now, 300, |s| (if s < 3 { 40_000 } else { 0 }, false)), None);
        // A program that unpacks as it reads.
        assert_eq!(dropped_after(&d, now, 300, |s| (30_000, s % 10 == 0)), None);
        // 60 KB/s is slow, and not this slow.
        assert_eq!(dropped_after(&d, now, 300, |_| (60_000, false)), None);
    }

    #[test]
    fn a_download_that_begins_to_crawl_is_dropped_too() {
        let now = Instant::now();
        let d = Downloads::new(Pace::REAL);
        assert_eq!(dropped_after(&d, now, 60, |s| (if s <= 5 { 2_000_000 } else { 25_000 }, false)), Some(25));
    }

    #[test]
    fn only_servers_that_hand_out_files() {
        for host in ["release-assets.githubusercontent.com", "Files.PythonHosted.org", "us.aws.cdn.hf.co", "cas-bridge.xethub.hf.co", "nodejs.org."] {
            assert!(hands_out_files(host), "{host}");
        }
        for host in ["api.anthropic.com", "github.com", "openrouter.ai", "huggingface.co", "evil-nodejs.org", "cdn.hf.co.evil.example", "192.168.1.5"] {
            assert!(!hands_out_files(host), "{host}");
        }
    }
}
