//! A download that crawls is dropped, so that its program fetches the rest on a new connection (#2161).
//!
//! Seen on test machines: of 18 downloads of one file from GitHub's file servers, 3 ran at 20 to 40 KB/s to
//! their end and the others at over 20 MB/s. A slow connection stays slow for its whole life and a new one is
//! nearly always fast. Hermes's setup fetches 300 MB over eight connections a file, keeps what it has when a
//! connection breaks and asks for the rest again; it never breaks one itself, so its setup ran into its limit
//! of 25 minutes with 115 of 120 MB there.
//!
//! What crawls is told from a line that is slow by other downloads: only when one of them was at least
//! [`Pace::fast`] within [`LATELY`]. On a line that is slow for everything nothing is ever dropped. And from one
//! server only [`MOST`] times in [`REST`], whatever else is fast, one less than the attempts Hermes makes. The
//! connection that is spared by that is never judged again: a line that has just become slow, or a file its
//! server always hands out slowly, still ends in a slow download, not in none. A program that never tries a
//! second time (a plain `curl -O`) sees its download fail where it used to end slowly; run again, it is nearly
//! always fast, and from the fourth on it is spared.
//!
//! Only servers that hand out files ([`hands_out_files`]): the answer of a model comes slowly for minutes and is
//! no download. And only while the program asks for nothing and sends nothing: an upload, or many small files one
//! after the other on one connection, bring little a second and are not slow.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long ago another download may have been fast.
const LATELY: Duration = Duration::from_secs(600);
/// Seconds looked at.
const WINDOW: usize = 20;
/// In this many of them something came: a connection kept open for later is quiet, not crawling.
const BUSY: usize = 15;
/// In more than this many of them the program sent something: it asks, or uploads. (A download over HTTP/2 sends a
/// few bytes now and then to say that it has room.)
const ASKS: usize = 2;
/// Drops of one server's connections, and for how long they count. Those that crawl in the same moments
/// ([`TOGETHER`]) are one program's and count once: it asks for all their parts again at once.
const MOST: usize = 3;
const REST: Duration = Duration::from_secs(300);
const TOGETHER: Duration = Duration::from_secs(10);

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
    let host = plain(host);
    NAMES.contains(&host.as_str()) || UNDER.iter().any(|u| host.ends_with(u))
}

/// A server's name as it is compared and counted.
fn plain(host: &str) -> String {
    host.trim_end_matches('.').to_ascii_lowercase()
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
    /// When a download was last fast.
    fast: Option<Instant>,
    /// By server, when its connections were dropped, within [`REST`].
    dropped: HashMap<String, Vec<Instant>>,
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
            line.fast = Some(now);
        }
    }

    /// What becomes of a connection to `host` that crawls now; a drop is counted.
    fn judge(&self, host: &str, now: Instant) -> Verdict {
        let Ok(mut line) = self.line.lock() else { return Verdict::Later };
        let since = |at: &Instant| now.saturating_duration_since(*at);
        if line.fast.as_ref().is_none_or(|at| since(at) >= LATELY) {
            return Verdict::Later;
        }
        line.dropped.retain(|_, at| {
            at.retain(|at| since(at) < REST);
            !at.is_empty()
        });
        let drops = line.dropped.entry(host.to_string()).or_default();
        if drops.last().is_some_and(|at| since(at) < TOGETHER) {
            return Verdict::Drop;
        }
        if drops.len() >= MOST {
            return Verdict::Spare;
        }
        drops.push(now);
        Verdict::Drop
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Drop,
    /// The server has had its share: this one goes on to its end.
    Spare,
    /// Nothing else is fast: asked again next second.
    Later,
}

/// What went through a connection in one second.
#[derive(Debug, Default, Clone, Copy)]
pub struct Second {
    /// Bytes from the server.
    pub came: u64,
    /// The program sent something.
    pub asked: bool,
    /// The program did not take what came as fast as it came: the server is not the slow one.
    pub held: bool,
}

/// One connection to `host`, second by second.
pub struct Meter {
    host: String,
    seconds: VecDeque<Second>,
    spared: bool,
}

impl Meter {
    pub fn new(host: &str) -> Self {
        Self { host: plain(host), seconds: VecDeque::with_capacity(WINDOW + 1), spared: false }
    }

    /// Another second is over. True when this connection is to be dropped.
    pub fn second(&mut self, second: Second, downloads: &Downloads, now: Instant) -> bool {
        if second.came >= downloads.pace.fast {
            downloads.was_fast(now);
        }
        if self.spared {
            return false;
        }
        if second.held {
            self.seconds.clear();
            return false;
        }
        self.seconds.push_back(second);
        if self.seconds.len() > WINDOW {
            self.seconds.pop_front();
        }
        let many = |of: fn(&Second) -> bool| self.seconds.iter().filter(|s| of(s)).count();
        let crawls = self.seconds.len() == WINDOW
            && many(|s| s.came > 0) >= BUSY
            && many(|s| s.asked) <= ASKS
            && self.seconds.iter().map(|s| s.came).sum::<u64>() < downloads.pace.slow * WINDOW as u64;
        let verdict = if crawls { downloads.judge(&self.host, now) } else { Verdict::Later };
        self.spared = verdict == Verdict::Spare;
        verdict == Verdict::Drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GITHUB: &str = "release-assets.githubusercontent.com";
    const SLOWLY: Second = Second { came: 30_000, asked: false, held: false };

    /// After how many seconds a download that begins at `start` is dropped, of `most`.
    fn dropped_after(d: &Downloads, start: Instant, most: u64, second: impl Fn(u64) -> Second) -> Option<u64> {
        let mut meter = Meter::new(GITHUB);
        (1..=most).find(|s| meter.second(second(*s), d, start + Duration::from_secs(*s)))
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
        assert!(!Meter::new(GITHUB).second(Second { came: 5_000_000, ..SLOWLY }, &d, now));
        assert_eq!(dropped_after(&d, now, 60, |_| SLOWLY), Some(20));
    }

    #[test]
    fn on_a_line_that_is_slow_for_everything_nothing_is_dropped() {
        let now = Instant::now();
        assert_eq!(dropped_after(&Downloads::new(Pace::REAL), now, 3600, |_| SLOWLY), None);
        // It was fast, but more than ten minutes ago.
        assert_eq!(dropped_after(&on_a_fast_line(now), now + LATELY, 3600, |_| SLOWLY), None);
    }

    #[test]
    fn a_file_that_is_always_slow_is_left_alone_after_three_though_others_are_fast() {
        let (mut now, d) = (Instant::now(), Downloads::new(Pace::REAL));
        for _ in 0..3 {
            d.was_fast(now);
            assert_eq!(dropped_after(&d, now, 60, |_| SLOWLY), Some(20));
            now += Duration::from_secs(22);
        }
        // Its fourth attempt goes on to its end, an hour, with a fast download beside it all the time.
        let mut fourth = Meter::new("Release-Assets.githubusercontent.com.");
        for s in 1..=3600 {
            let at = now + Duration::from_secs(s);
            d.was_fast(at);
            assert!(!fourth.second(SLOWLY, &d, at), "dropped after {s} seconds");
        }
        let now = now + Duration::from_secs(3600);
        // Another server's connection is not held to that.
        let mut other = Meter::new("nodejs.org");
        assert_eq!((1..60).find(|s| other.second(SLOWLY, &d, now + Duration::from_secs(*s))), Some(20));
    }

    #[test]
    fn what_crawls_in_the_same_moment_counts_once() {
        let now = Instant::now();
        let d = on_a_fast_line(now);
        for _ in 0..8 {
            assert_eq!(dropped_after(&d, now, 60, |_| SLOWLY), Some(20), "one of eight parts of one file");
        }
        assert_eq!(d.line.lock().unwrap().dropped[GITHUB].len(), 1);
    }

    #[test]
    fn what_is_quiet_or_held_back_by_its_program_is_no_crawl() {
        let now = Instant::now();
        let d = on_a_fast_line(now);
        // Kept open after a small file.
        assert_eq!(dropped_after(&d, now, 300, |s| Second { came: if s < 3 { 40_000 } else { 0 }, ..SLOWLY }), None);
        // A program that unpacks as it reads.
        assert_eq!(dropped_after(&d, now, 300, |s| Second { held: s % 10 == 0, ..SLOWLY }), None);
        // 60 KB/s is slow, and not this slow.
        assert_eq!(dropped_after(&d, now, 300, |_| Second { came: 60_000, ..SLOWLY }), None);
    }

    #[test]
    fn an_upload_and_many_small_files_are_no_crawl() {
        let now = Instant::now();
        let d = on_a_fast_line(now);
        assert_eq!(dropped_after(&d, now, 300, |_| Second { came: 9, asked: true, held: false }), None);
        assert_eq!(dropped_after(&d, now, 300, |s| Second { asked: s % 5 == 0, ..SLOWLY }), None, "a new file every five seconds");
        // One that says now and then that it has room is a download all the same.
        assert_eq!(dropped_after(&d, now, 60, |s| Second { asked: s % 15 == 0, ..SLOWLY }), Some(20));
    }

    #[test]
    fn a_download_that_begins_to_crawl_is_dropped_too() {
        let now = Instant::now();
        let d = Downloads::new(Pace::REAL);
        assert_eq!(dropped_after(&d, now, 60, |s| Second { came: if s <= 5 { 2_000_000 } else { 25_000 }, asked: s == 1, held: false }), Some(25));
    }

    #[test]
    fn only_servers_that_hand_out_files() {
        for host in [GITHUB, "Files.PythonHosted.org", "us.aws.cdn.hf.co", "cas-bridge.xethub.hf.co", "nodejs.org."] {
            assert!(hands_out_files(host), "{host}");
        }
        for host in ["api.anthropic.com", "github.com", "openrouter.ai", "huggingface.co", "evil-nodejs.org", "cdn.hf.co.evil.example", "192.168.1.5"] {
            assert!(!hands_out_files(host), "{host}");
        }
    }
}
