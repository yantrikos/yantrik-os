//! What the shell and the session-lock client (`yantrik-lock`) both need about the lock screen,
//! once: the avatar's letter, and a picture's size read from its header before anything decodes
//! it. The lock client cannot depend on the shell, and both depend on the kit.

/// The letter in the avatar disc: the first letter or digit of the name, upper-cased; nothing for
/// no name.
pub fn initial_of(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

/// Width and height of a PNG or JPEG, from its header alone; `None` for any other format or a
/// header that does not parse. A picture is checked with this before it is decoded, because a
/// small file can claim a picture of billions of pixels and the decoder would try to hold them.
pub fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    png_size(bytes).or_else(|| jpeg_size(bytes))
}

/// From a PNG's IHDR, which by the format is the first chunk.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let be =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Some((be(16), be(20)))
}

/// From a JPEG's first start-of-frame marker (SOF0–SOF15, less DHT, JPG and DAC).
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1; // fill byte
            continue;
        }
        let len = u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]) as usize;
        let is_sof = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            if at + 9 > bytes.len() {
                return None;
            }
            let h = u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]) as u32;
            return Some((w, h));
        }
        if len < 2 {
            return None;
        }
        at += 2 + len;
    }
    None
}


// ── The password check and the unlock ledger, shared by the shell and `yantrik-lock --standalone` (#1609) ──

use std::io::Write;
use std::time::{Duration, Instant};

/// Whether `passwd -S` says, in so many words, that the account has no password: `NP` (none) or
/// `L`/`LK` (locked). Only that answer earns the PIN. Anything else, including no answer at all,
/// is a password (a same-uid process can make `passwd` fail to start, by exhausting the process
/// limit, and a failure must not hand it the PIN it can write).
pub fn says_no_password(status_line: &str) -> bool {
    matches!(status_line.split_whitespace().nth(1), Some("NP" | "L" | "LK"))
}

/// How long the next attempt waits after the `failures`-th wrong one in a row: nothing for the
/// first three typos, then 1, 2, 4 … seconds, at most 30.
pub fn delay_after(failures: u32) -> Duration {
    if failures < 3 {
        return Duration::ZERO;
    }
    Duration::from_secs((1u64 << (failures - 3).min(5)).min(30))
}

/// What one attempt at unlocking came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Open,
    /// Wrong; the next attempt is refused unchecked for this long (zero: straight away).
    Wrong(Duration),
    /// Too soon after a wrong one: not checked at all.
    Wait(Duration),
}

/// Wrong answers in a row, and when the next may be checked.
#[derive(Debug, Default)]
pub struct Ledger {
    failures: u32,
    not_before: Option<Instant>,
}

impl Ledger {
    pub const fn new() -> Self {
        Ledger { failures: 0, not_before: None }
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// One attempt at `now`. `check` runs only when an attempt is due, so a burst of guesses costs
    /// the guesser the wait, not the machine a check each.
    pub fn attempt(&mut self, now: Instant, check: impl FnOnce() -> bool) -> Attempt {
        if let Some(due) = self.not_before {
            if now < due {
                return Attempt::Wait(due - now);
            }
        }
        if check() {
            *self = Ledger::new();
            return Attempt::Open;
        }
        self.failures += 1;
        let wait = delay_after(self.failures);
        self.not_before = (!wait.is_zero()).then(|| now + wait);
        Attempt::Wrong(wait)
    }
}

/// Whether `input` is the PIN `stored` holds (both trimmed, as the file is written by hand).
pub fn pin_matches(stored: &str, input: &str) -> bool {
    stored.trim() == input.trim()
}

/// What `unix_chkpwd` is asked, and what goes down its stdin: the password check (`nonull`), and
/// the password NUL-terminated, exactly as typed. `chkexpiry` (which once stood here) never reads
/// the password and passes every account that has not expired.
pub fn chkpwd_request(password: &str) -> (&'static str, Vec<u8>) {
    let mut stdin = password.as_bytes().to_vec();
    stdin.push(0);
    ("nonull", stdin)
}

/// What the helper said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chkpwd {
    Accepted,
    /// Final: a wrong password, or a password that cannot be one (empty, or holding a NUL, which
    /// the helper would read as its end).
    Refused,
    /// The helper could not be run at all.
    NoHelper,
}

/// Check `password` for `username` with PAM's setgid-shadow helper, run as the account itself
/// (it checks only its caller's own password).
pub fn check_with_chkpwd(username: &str, password: &str) -> Chkpwd {
    if password.is_empty() || password.contains('\0') {
        return Chkpwd::Refused;
    }
    for path in ["/usr/sbin/unix_chkpwd", "/sbin/unix_chkpwd"] {
        if !std::path::Path::new(path).exists() {
            continue;
        }
        let (mode, stdin) = chkpwd_request(password);
        let spawned = std::process::Command::new(path)
            .args([username, mode])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else { continue };
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(&stdin);
        }
        return match child.wait() {
            Ok(status) if status.success() => Chkpwd::Accepted,
            _ => Chkpwd::Refused,
        };
    }
    Chkpwd::NoHelper
}

// ── The guard's hand-over to the shell (#1609) ──

/// Where the standalone lock client tells the shell what it did, under the session's runtime
/// directory (per boot, per user; the shell clears it at its own start).
pub const GUARD_MARKER: &str = "yantrik-sleep-guard-lock";

/// What the standalone client wrote: it holds the lock, or the person unlocked it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuardMark {
    Held,
    Unlocked,
}

impl GuardMark {
    pub fn text(self) -> &'static str {
        match self {
            GuardMark::Held => "held",
            GuardMark::Unlocked => "unlocked",
        }
    }

    pub fn parse(text: &str) -> Option<GuardMark> {
        match text.trim() {
            "held" => Some(GuardMark::Held),
            "unlocked" => Some(GuardMark::Unlocked),
            _ => None,
        }
    }
}

/// What a shell that finds a standalone lock behind it does about a lock request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchUp {
    /// The guard did nothing: lock as asked.
    Normal,
    /// The standalone client still holds the lock: close the vault, end the readers, replace the
    /// client with the shell's own, and lock as asked.
    ReplaceClient,
    /// The person already unlocked in the standalone client: close the vault, end the readers,
    /// and do not lock a second time.
    VaultOnly,
}

/// `mark` is what the marker says (`None`: no marker, or one that does not parse; a marker the
/// shell cannot read as its own is no reason to skip a lock).
pub fn catch_up(mark: Option<GuardMark>) -> CatchUp {
    match mark {
        None => CatchUp::Normal,
        Some(GuardMark::Held) => CatchUp::ReplaceClient,
        Some(GuardMark::Unlocked) => CatchUp::VaultOnly,
    }
}

/// How long after the shell finds that the person already unlocked in the standalone client it
/// treats lock requests as done. The `PrepareForSleep` events queued while it was frozen are
/// handled within moments of it running again; a sleep a person starts after this lock is real.
pub const SKIP_WINDOW: Duration = Duration::from_secs(5);

/// Whether a lock request at `now` is still one of the stale ones: the window opened at `since`.
pub fn skip_active(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|t| now >= t && now - t < SKIP_WINDOW)
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn the_ledger_waits_after_three_and_clears_on_a_right_one() {
        let t0 = Instant::now();
        let mut l = Ledger::new();
        for _ in 0..2 {
            assert_eq!(l.attempt(t0, || false), Attempt::Wrong(Duration::ZERO));
        }
        assert_eq!(l.attempt(t0, || false), Attempt::Wrong(Duration::from_secs(1)));
        let mut checked = false;
        let soon = l.attempt(t0 + Duration::from_millis(500), || {
            checked = true;
            true
        });
        assert!(matches!(soon, Attempt::Wait(_)) && !checked, "nothing is checked inside the wait");
        assert_eq!(l.attempt(t0 + Duration::from_secs(1), || true), Attempt::Open);
        assert_eq!(l.failures(), 0);
    }

    #[test]
    fn delays_never_pass_half_a_minute() {
        let secs: Vec<u64> = (1..=12).map(|n| delay_after(n).as_secs()).collect();
        assert_eq!(secs, [0, 0, 1, 2, 4, 8, 16, 30, 30, 30, 30, 30]);
    }

    #[test]
    fn only_a_plain_no_password_answer_earns_the_pin() {
        assert!(!says_no_password("yantrik P 2026-09-17 0 99999 7 -1"));
        assert!(says_no_password("yantrik NP 2026-09-17 0 99999 7 -1"));
        assert!(says_no_password("yantrik L 2026-09-17 0 99999 7 -1"));
        assert!(!says_no_password(""));
    }

    #[test]
    fn the_helper_is_asked_to_check_the_password_as_typed() {
        let (mode, stdin) = chkpwd_request("pa ss\u{e9}");
        assert_eq!(mode, "nonull");
        assert_eq!(stdin, b"pa ss\xc3\xa9\0", "the password, then NUL; no newline");
    }

    #[test]
    fn an_impossible_password_is_refused_before_the_helper_is_asked() {
        assert_eq!(check_with_chkpwd("nobody-at-all", ""), Chkpwd::Refused);
        assert_eq!(check_with_chkpwd("nobody-at-all", "right\0junk"), Chkpwd::Refused);
    }

    #[test]
    fn the_skip_window_covers_the_stale_events_and_not_a_later_sleep() {
        let t = Instant::now();
        assert!(!skip_active(None, t));
        assert!(skip_active(Some(t), t));
        assert!(skip_active(Some(t), t + Duration::from_secs(4)));
        assert!(!skip_active(Some(t), t + SKIP_WINDOW), "a sleep five seconds on is a real one");
    }

    #[test]
    fn a_pin_is_compared_trimmed() {
        assert!(pin_matches("1234\n", " 1234"));
        assert!(!pin_matches("1234", "1235"));
        assert!(!pin_matches("", "1"));
    }

    #[test]
    fn the_marker_round_trips_and_an_unreadable_one_locks_as_asked() {
        for m in [GuardMark::Held, GuardMark::Unlocked] {
            assert_eq!(GuardMark::parse(m.text()), Some(m));
        }
        assert_eq!(GuardMark::parse("held\n"), Some(GuardMark::Held));
        assert_eq!(GuardMark::parse("garbage"), None);
        assert_eq!(catch_up(None), CatchUp::Normal);
        assert_eq!(catch_up(GuardMark::parse("")), CatchUp::Normal);
        assert_eq!(catch_up(Some(GuardMark::Held)), CatchUp::ReplaceClient);
        assert_eq!(catch_up(Some(GuardMark::Unlocked)), CatchUp::VaultOnly);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_avatar_letter_is_the_first_letter_of_the_name() {
        assert_eq!(initial_of("Pranab"), "P");
        assert_eq!(initial_of("  ørjan"), "Ø");
        assert_eq!(initial_of("\"quoted\""), "Q");
        assert_eq!(initial_of(""), "");
    }

    #[test]
    fn a_png_header_gives_its_size() {
        let mut b = vec![
            0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13,
        ];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&2560u32.to_be_bytes());
        b.extend_from_slice(&1600u32.to_be_bytes());
        assert_eq!(picture_size(&b), Some((2560, 1600)));
    }

    #[test]
    fn a_jpeg_header_gives_its_size_past_other_segments() {
        // SOI, an APP0 segment of 16 bytes, then SOF0 claiming 65000×40000.
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        b.extend_from_slice(&[0u8; 14]);
        b.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        b.extend_from_slice(&40000u16.to_be_bytes());
        b.extend_from_slice(&65000u16.to_be_bytes());
        assert_eq!(picture_size(&b), Some((65000, 40000)));
    }

    #[test]
    fn anything_else_has_no_size() {
        assert_eq!(picture_size(b"GIF89a......"), None);
        assert_eq!(picture_size(b""), None);
        assert_eq!(
            picture_size(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01]),
            None,
            "a segment shorter than its own length field"
        );
    }
}
