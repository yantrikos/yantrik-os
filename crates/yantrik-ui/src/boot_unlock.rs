//! Signed in by the disk's password (the macOS FileVault model).
//!
//! On an encrypted install the person types their password once, on the Yantrik pre-boot screen,
//! and the root opens with it. The initramfs leaves a root-only, one-shot marker in /run when, and
//! only when, a person typed it in this boot (deploy/yantrik-os/boot-unlock/local-bottom). The
//! shell asks a root helper about it once, as it starts, over `/run/yantrik-boot-unlock.sock`; the
//! helper uses the marker up and answers `typed <user>`, `typed <user> <key>` or `no` (boot-unlock/consume).
//!
//! The answer opens the desktop only for the account it names, the one whose password was
//! enrolled at install and is still unchanged, while the disk's LUKS header still has only the
//! one keyslot enrolled with it (so no other secret opens the disk). Only that account may ask
//! (group yantrik-boot-unlock; the helper checks the asker's uid, that it runs in the desktop session's
//! cgroup, and that it is this program). Every other answer, and
//! every failure to get one (no socket, a timeout, nonsense), is `no`, and the lock screen asks as
//! it always has. The password itself is never here: the helper knows only that it was typed, and
//! may add the key the initramfs made from it (`yantrik_boot_key`), which opens the vault (`boot_key`).

use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use yantrik_boot_key::Key;

/// Where the root helper answers.
pub const SOCKET: &str = "/run/yantrik-boot-unlock.sock";
/// The helper answers at once; anything slower is no answer.
const WAIT: Duration = Duration::from_secs(3);
/// The longest line the helper may send: `typed `, an account of 32 characters, a space, the key's 64 digits, and the line end.
const MOST_LINE: usize = "typed ".len() + 32 + 1 + yantrik_boot_key::LEN * 2 + 1;

/// What the helper said.
pub enum Answer {
    /// A person typed the disk's password in this boot, and it is still this account's. `key` is what that password made for the
    /// vault (`yantrik_boot_key`), when the helper had one to give.
    Typed { user: String, key: Option<Key> },
    /// Anything else.
    No,
}

// By hand: the name of the arm, not the account and not the key.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Answer::Typed { .. } => "Typed",
            Answer::No => "No",
        })
    }
}

impl Answer {
    /// The key, if there was one, and nothing else of the answer. Whoever asks for it has decided that this start signs in.
    pub fn into_key(self) -> Option<Key> {
        match self {
            Answer::Typed { key, .. } => key,
            Answer::No => None,
        }
    }
}

/// One line from the helper, read strictly: `typed <account>` and `typed <account> <64 digits of the key>`, and nothing else counts.
pub fn parse(reply: &str) -> Answer {
    let Some(line) = reply.strip_suffix('\n') else { return Answer::No };
    if line.contains('\n') {
        return Answer::No;
    }
    let Some(rest) = line.strip_prefix("typed ") else { return Answer::No };
    let (user, key) = match rest.split_once(' ') {
        None => (rest, None),
        Some((user, hex)) => match Key::from_hex(hex) {
            Some(key) => (user, Some(key)),
            None => return Answer::No,
        },
    };
    if plausible_account(user) {
        Answer::Typed { user: user.to_string(), key }
    } else {
        Answer::No
    }
}

fn plausible_account(user: &str) -> bool {
    let mut chars = user.chars();
    matches!(chars.next(), Some('a'..='z' | '_'))
        && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-'))
        && user.len() <= 32
}

/// The bytes of one reply: as many as the longest line, and one more, so that a longer one is seen to be longer. Wiped when it goes
/// out of scope, on every way out of [`ask`]: the line may hold the key.
struct Line {
    bytes: [u8; MOST_LINE + 1],
    len: usize,
}

impl Drop for Line {
    fn drop(&mut self) {
        yantrik_boot_key::wipe(&mut self.bytes);
    }
}

/// Ask the helper at `socket`, once. It uses the marker up whatever this does with the answer.
pub fn ask(socket: &Path) -> Answer {
    let Ok(mut stream) = UnixStream::connect(socket) else { return Answer::No };
    if stream.set_read_timeout(Some(WAIT)).is_err() {
        return Answer::No;
    }
    // One buffer of the whole size, never grown, so no copy of the line is left behind by a reallocation. A line that fills it
    // is longer than the longest there is, ends in no line end, and is no answer.
    let mut line = Line { bytes: [0; MOST_LINE + 1], len: 0 };
    while line.len < line.bytes.len() {
        match stream.read(&mut line.bytes[line.len..]) {
            Ok(0) => break,
            Ok(n) => line.len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return Answer::No,
        }
    }
    match std::str::from_utf8(&line.bytes[..line.len]) {
        Ok(text) => parse(text),
        Err(_) => Answer::No,
    }
}

/// Whether the session starts signed in: the helper's `typed` names `me`.
pub fn signs_in(answer: &Answer, me: Option<&str>) -> bool {
    matches!((answer, me), (Answer::Typed { user, .. }, Some(me)) if user == me)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    /// `typed <user>` with no key, as the helper answers when it has none to give.
    fn typed(user: &str) -> Answer {
        Answer::Typed { user: user.into(), key: None }
    }

    /// What the helper's answer says: `None` for `no`, else the account and the key's hex.
    fn said(answer: &Answer) -> Option<(&str, Option<String>)> {
        match answer {
            Answer::Typed { user, key } => Some((user, key.as_ref().map(|k| k.to_hex().to_string()))),
            Answer::No => None,
        }
    }

    const HEX: &str = "d4d1d11075513f94a5291326731d75f05d62e351c2a5d33f0f546aaa47c6d30f";

    #[test]
    fn only_typed_and_an_account_name_is_an_answer() {
        assert_eq!(said(&parse("typed pranab\n")), Some(("pranab", None)));
        assert!(matches!(parse("no\n"), Answer::No));
        assert!(matches!(parse(""), Answer::No), "absent means the lock screen");
        for bad in [
            "typed pranab",
            "typed \n",
            "typed Pranab\n",
            "typed pranab\ntyped root\n",
            "typed ../../etc\n",
            "TYPED pranab\n",
            "typed pranab \n",
            "typed  pranab\n",
        ] {
            assert!(matches!(parse(bad), Answer::No), "{bad:?}");
        }
    }

    /// The line `consume` sends when it hands the key over: the account, one space, 64 digits.
    #[test]
    fn a_key_is_read_only_in_its_exact_form() {
        let parsed = parse(&format!("typed pranab {HEX}\n"));
        assert_eq!(said(&parsed), Some(("pranab", Some(HEX.into()))));
        for bad in [
            format!("typed pranab {HEX}"),
            format!("typed pranab {}\n", &HEX[..63]),
            format!("typed pranab {HEX}0\n"),
            format!("typed pranab {}\n", HEX.to_uppercase()),
            format!("typed pranab  {HEX}\n"),
            format!("typed pranab {HEX} \n"),
            format!("typed pranab {HEX}\n\n"),
            format!("typed pranab\t{HEX}\n"),
            format!("typed pranab {HEX} x\n"),
            format!("typed {HEX}\n"),
            format!("typed Pranab {HEX}\n"),
            format!("typed pranab {}g\n", &HEX[..63]),
            format!("no {HEX}\n"),
            format!("typed pranab {HEX}\ntyped pranab {HEX}\n"),
        ] {
            assert!(matches!(parse(&bad), Answer::No), "{bad:?}");
        }
    }

    /// The longest line there is: a 32-character account, and the key.
    #[test]
    fn the_longest_line_is_read_and_one_byte_more_is_not() {
        let user = "a".repeat(32);
        let longest = format!("typed {user} {HEX}\n");
        assert_eq!(longest.len(), MOST_LINE);
        assert!(said(&parse(&longest)).is_some());
        let longer = format!("typed {user}b {HEX}\n");
        assert!(matches!(parse(&longer), Answer::No), "an account name of 33 is not one");
    }

    #[test]
    fn it_signs_in_only_the_account_it_names() {
        let answer = typed("pranab");
        assert!(signs_in(&answer, Some("pranab")));
        assert!(!signs_in(&answer, Some("guest")), "another account's password does not open this one");
        assert!(!signs_in(&answer, None), "not knowing who we are is not signed in");
        assert!(!signs_in(&Answer::No, Some("pranab")));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yantrik-boot-unlock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The helper answers once and is used up (consume), so the second shell to ask locks.
    #[test]
    fn the_first_question_is_answered_and_the_second_is_no() {
        let dir = scratch("once");
        let sock = dir.join("s");
        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let mut used = false;
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let reply = if used { "no\n".to_string() } else { format!("typed pranab {HEX}\n") };
                used = true;
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        assert_eq!(said(&ask(&sock)), Some(("pranab", Some(HEX.into()))));
        assert!(matches!(ask(&sock), Answer::No));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line that arrives in pieces is one line.
    #[test]
    fn a_line_that_arrives_in_pieces_is_read_whole() {
        let dir = scratch("pieces");
        let sock = dir.join("s");
        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let line = format!("typed pranab {HEX}\n");
            for piece in line.as_bytes().chunks(7) {
                stream.write_all(piece).unwrap();
                stream.flush().unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        assert_eq!(said(&ask(&sock)), Some(("pranab", Some(HEX.into()))));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_helper_or_a_silent_one_is_the_lock_screen() {
        let dir = scratch("absent");
        assert!(matches!(ask(&dir.join("missing")), Answer::No));
        let sock = dir.join("silent");
        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            std::thread::sleep(WAIT + Duration::from_millis(500));
        });
        assert!(matches!(ask(&sock), Answer::No), "a helper that never answers");
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line longer than the longest there is, even one that ends in a line end, is no answer.
    #[test]
    fn a_longer_line_than_there_is_is_no_answer() {
        let dir = scratch("longer");
        let sock = dir.join("s");
        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let line = format!("typed pranab {HEX}{}\n", "0".repeat(200));
                let _ = stream.write_all(line.as_bytes());
            }
        });
        assert!(matches!(ask(&sock), Answer::No));
        assert!(matches!(ask(&sock), Answer::No));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The key goes on only from an answer that names this account; the one that does not hands over nothing.
    #[test]
    fn the_key_is_handed_on_once_and_only_to_the_account_it_names() {
        let answer = parse(&format!("typed pranab {HEX}\n"));
        assert!(signs_in(&answer, Some("pranab")));
        assert_eq!(answer.into_key().map(|k| k.to_hex().to_string()), Some(HEX.into()));
        assert!(parse("typed pranab\n").into_key().is_none(), "none given, none handed on");
        assert!(Answer::No.into_key().is_none());
    }

    #[test]
    fn nothing_of_the_key_is_printed() {
        let answer = parse(&format!("typed pranab {HEX}\n"));
        assert!(!format!("{answer:?}").contains(&HEX[..16]));
        assert_eq!(format!("{answer:?}"), "Typed", "the name of the arm, not the account and not the key");
        assert_eq!(format!("{:?}", Answer::No), "No");
    }
}
