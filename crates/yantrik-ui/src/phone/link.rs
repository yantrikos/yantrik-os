//! Which Telegram account is the person's: the code that says so, and the record of it. It is the
//! account that is linked and not a device: whoever is signed in to it can ask.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long a code is good.
pub const LIFE: Duration = Duration::from_secs(10 * 60);
/// Wrong codes, from whoever sent them, that end a code: six digits cannot be walked.
pub const WRONG_MOST: usize = 5;

/// A six-digit code on the person's screen. The first private chat that sends it is theirs.
pub struct Code {
    pub digits: String,
    until: Instant,
    wrong: usize,
}

/// What a message was to a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Right,
    /// Six other digits.
    Wrong,
    /// Anything else ("/start", "hello"): no try, and no answer.
    NoCode,
}

impl Code {
    /// A new code, from the operating system's randomness. `None` without it.
    pub fn fresh(now: Instant) -> Option<Code> {
        let hex = yantrik_harness::random_hex(8).ok()?;
        let digits = format!("{:06}", u64::from_str_radix(&hex, 16).ok()? % 1_000_000);
        Some(Code { digits, until: now + LIFE, wrong: 0 })
    }

    pub fn expired(&self, now: Instant) -> bool {
        now >= self.until
    }

    pub fn burned(&self) -> bool {
        self.wrong >= WRONG_MOST
    }

    /// A private chat sent `text`. Right only while the code is good.
    pub fn hear(&mut self, text: &str, now: Instant) -> Heard {
        let text = text.trim();
        if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
            Heard::NoCode
        } else if text == self.digits && !self.burned() && !self.expired(now) {
            Heard::Right
        } else {
            self.wrong += 1;
            Heard::Wrong
        }
    }
}

/// The account that is linked. The bot's key is not in it: that is in the credential vault.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The bot's name on Telegram.
    pub bot: String,
    /// The private chat, which is its person's id too.
    pub chat: String,
    /// The first name its person has on Telegram.
    pub person: String,
}

// By hand, so that neither a name nor an id reaches a log through `{:?}`.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Link(<the person's account>)")
    }
}

/// The link kept at `file`; none where there is none, or none that can be read.
pub fn read(file: &Path) -> Option<Link> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str(&text).ok().filter(|l: &Link| !l.chat.is_empty())
}

/// Keep `link` at `file`, for its owner alone, or remove what is there.
pub fn keep(file: &Path, link: Option<&Link>) -> Result<(), String> {
    match link {
        Some(link) => {
            let text = serde_json::to_vec_pretty(link).map_err(|e| e.to_string())?;
            crate::private_file::write(file, &text, crate::private_file::Publish::Replace, || Ok(()))
        }
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(now: Instant) -> Code {
        Code { digits: "048213".into(), until: now + LIFE, wrong: 0 }
    }

    #[test]
    fn a_code_is_six_digits_and_another_each_time() {
        let now = Instant::now();
        let codes: std::collections::HashSet<String> = (0..20).map(|_| Code::fresh(now).unwrap().digits).collect();
        assert!(codes.iter().all(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_digit())));
        assert!(codes.len() > 15, "{}", codes.len());
    }

    #[test]
    fn only_the_very_code_is_right_and_words_are_no_try() {
        let now = Instant::now();
        let mut c = code(now);
        for words in ["/start", "hello", "the code is 048213", "048 213", ""] {
            assert_eq!(c.hear(words, now), Heard::NoCode, "{words}");
        }
        assert_eq!(c.hear("48213", now), Heard::Wrong);
        assert_eq!(c.hear(" 048213\n", now), Heard::Right);
    }

    #[test]
    fn the_fifth_wrong_code_burns_it_whoever_sent_them() {
        let now = Instant::now();
        let mut c = code(now);
        for n in 0..WRONG_MOST {
            assert!(!c.burned());
            assert_eq!(c.hear(&format!("{n:06}"), now), Heard::Wrong);
        }
        assert!(c.burned());
        assert_eq!(c.hear("048213", now), Heard::Wrong, "the right one is no good any more");
    }

    #[test]
    fn a_code_is_good_for_ten_minutes() {
        let now = Instant::now();
        assert_eq!(code(now).hear("048213", now + LIFE - Duration::from_secs(1)), Heard::Right);
        assert_eq!(code(now).hear("048213", now + LIFE), Heard::Wrong);
        assert!(code(now).expired(now + LIFE));
    }

    #[test]
    fn the_record_is_its_owners_alone_and_holds_no_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("phone.json");
        assert!(read(&file).is_none());
        let link = Link { bot: "a_bot".into(), chat: "42".into(), person: "Ada".into() };
        keep(&file, Some(&link)).unwrap();
        assert!(read(&file) == Some(link.clone()));
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!format!("{link:?}").contains("Ada") && !format!("{link:?}").contains("42"));
        keep(&file, None).unwrap();
        keep(&file, None).unwrap();
        assert!(read(&file).is_none());
        // One that an earlier build kept, with more in it.
        std::fs::write(&file, r#"{"bot":"a_bot","chat":"42","person":"Ada","while_locked":{"calendar":true}}"#).unwrap();
        assert!(read(&file) == Some(link));
        std::fs::write(&file, "{").unwrap();
        assert!(read(&file).is_none(), "what cannot be read links nobody");
    }
}
