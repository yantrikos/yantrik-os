//! How many mail accounts the email service keeps, read from its own file and nothing else (#1864).
//!
//! The Settings row "Start work from my mail" has to say "Add a mail account in Email first" while the mail
//! sense is off, and the shell makes no call to the mail service while it is off. So the count comes from
//! the file the service keeps (`email.json`, a JSON list of accounts), read locally by this one function.
//! It returns a number and **nothing else**: no address, no server and no field of a record leaves it
//! (each record is skipped, never deserialized into anything).
//!
//! No file, or an empty one, is **no accounts**: that is how the service reads it, and it is how every machine
//! starts. `None` is "not known": the file cannot be read, or is not a list. It is never read as zero.

use std::path::{Path, PathBuf};

/// Where the service reads its accounts from: `YANTRIK_EMAIL_CONFIG` when set, else
/// `~/.config/yantrik/email.json` (the service's own rule).
pub fn path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("YANTRIK_EMAIL_CONFIG") {
        return PathBuf::from(explicit);
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".config/yantrik/email.json")
}

/// The most of the file that is read. An account list is a few kilobytes; more is not one.
pub const MAX_BYTES: u64 = 1 << 20;

/// How many records the file at `file` holds; none when there is no file. `None` when it is unreadable, not a regular file (a
/// link, a pipe, a directory), over [`MAX_BYTES`], or not a list. The file is opened without following a link and
/// the descriptor is what is examined and read.
pub fn count_in(file: &Path) -> Option<usize> {
    use std::io::Read;
    let f = match crate::nofollow::open_file(file) {
        Ok(f) => f,
        Err(crate::nofollow::Refusal::Absent) => return Some(0),
        Err(_) => return None,
    };
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    f.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    if bytes.trim_ascii().is_empty() {
        return Some(0);
    }
    let list: Vec<serde::de::IgnoredAny> = serde_json::from_slice(&bytes).ok()?;
    Some(list.len())
}

/// Which of the service's three environment variables are set (it reads an account from the environment only when
/// all three are).
#[derive(Debug, Clone, Copy)]
pub struct EnvAccount {
    pub email: bool,
    pub password: bool,
    pub imap: bool,
}

impl EnvAccount {
    pub fn read() -> EnvAccount {
        let set = |k: &str| std::env::var_os(k).is_some();
        EnvAccount {
            email: set("YANTRIK_EMAIL"),
            password: set("YANTRIK_EMAIL_PASSWORD"),
            imap: set("YANTRIK_EMAIL_IMAP"),
        }
    }
    pub fn present(&self) -> bool {
        self.email && self.password && self.imap
    }
}

/// The file's count, with an account that is given only by the environment: it never reads as none. It may be the
/// same account as one in the file, so it is not added to a count that already has one.
pub fn with_env(file: Option<usize>, env_account: bool) -> Option<usize> {
    match (file, env_account) {
        (Some(0) | None, true) => Some(1),
        (n, _) => n,
    }
}

/// [`count_in`] for the service's own file, and the environment's account.
pub fn count() -> Option<usize> {
    with_env(count_in(&path()), EnvAccount::read().present())
}

/// The last count read, and when. `None` until the first read has finished.
static LAST: std::sync::Mutex<Option<(std::time::Instant, Option<usize>)>> =
    std::sync::Mutex::new(None);
static READING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How old a count may be before a new read is asked for.
const FRESH: std::time::Duration = std::time::Duration::from_secs(5);

/// The last count that was read, for a caller on the UI thread: it never touches the file itself. When the answer
/// is older than a few seconds (or there is none) a read is started on a thread of its own, and the next call
/// has it. `None` is "not known", which includes "not read yet".
pub fn cached() -> Option<usize> {
    let (stale, known) = match LAST.lock() {
        Ok(l) => match *l {
            Some((at, n)) => (at.elapsed() > FRESH, n),
            None => (true, None),
        },
        Err(_) => (true, None),
    };
    if stale && !READING.swap(true, std::sync::atomic::Ordering::AcqRel) {
        let spawned = std::thread::Builder::new()
            .name("mail-accounts-on-file".into())
            .spawn(|| {
                let n = count();
                if let Ok(mut l) = LAST.lock() {
                    *l = Some((std::time::Instant::now(), n));
                }
                READING.store(false, std::sync::atomic::Ordering::Release);
            });
        if spawned.is_err() {
            READING.store(false, std::sync::atomic::Ordering::Release);
        }
    }
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mail-accounts-on-file-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("email.json");
        std::fs::write(&f, body).unwrap();
        f
    }

    #[test]
    fn counts_records_and_reads_nothing_of_them() {
        assert_eq!(
            count_in(&file(
                "two",
                r#"[{"id":"a","email":"x@example.org","imap_server":"s"},{"anything":[1,2,{"k":null}]}]"#
            )),
            Some(2)
        );
        assert_eq!(count_in(&file("zero", "[]")), Some(0));
    }

    #[test]
    fn a_link_a_pipe_and_a_huge_file_are_not_read() {
        let real = file("real", "[{}]");
        let link = real.parent().unwrap().join("link.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(count_in(&link), None, "a link is refused, never followed");
        let fifo = real.parent().unwrap().join("pipe.json");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(count_in(&fifo), None, "a pipe is not a regular file");
        let big = format!("[{}]", vec!["{}"; MAX_BYTES as usize / 2].join(","));
        assert!(big.len() as u64 > MAX_BYTES);
        assert_eq!(
            count_in(&file("big", &big)),
            None,
            "over the cap is not read"
        );
    }

    #[test]
    fn an_account_given_only_by_the_environment_is_one() {
        let set = |imap: bool, email: bool, pw: bool| EnvAccount {
            email,
            password: pw,
            imap,
        };
        assert!(set(true, true, true).present());
        assert!(
            !set(true, true, false).present(),
            "a half-set environment is no account (the service's own rule)"
        );
        assert_eq!(
            with_env(Some(0), true),
            Some(1),
            "none in the file, one from the environment: never `none`"
        );
        assert_eq!(with_env(None, true), Some(1));
        assert_eq!(
            with_env(Some(2), true),
            Some(2),
            "the environment's may be one of the file's: never counted twice"
        );
        assert_eq!(with_env(Some(0), false), Some(0));
        assert_eq!(with_env(None, false), None);
    }

    #[test]
    fn the_cached_count_is_read_off_the_asking_thread() {
        // `cached` never reads a file itself: it answers from the last read and asks for a new one by a thread.
        let src = include_str!("mail_accounts_on_file.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        let cached = src
            .split("pub fn cached")
            .nth(1)
            .unwrap()
            .split("\n}\n")
            .next()
            .unwrap();
        assert!(
            !cached.contains("count_in(") && !cached.contains("fs::read"),
            "{cached}"
        );
        assert!(cached.contains("spawn"));
    }

    #[test]
    fn no_file_is_no_accounts_and_what_cannot_be_read_is_not_known() {
        // As the service reads it (`accounts::load_file`). A fresh machine once said "On. Not checked yet" for good.
        assert_eq!(count_in(Path::new("/nonexistent/dir/email.json")), Some(0));
        assert_eq!(count_in(&file("empty", " 
")), Some(0));
        assert_eq!(count_in(&file("object", r#"{"accounts":[{}]}"#)), None);
        assert_eq!(count_in(&file("junk", "[{")), None);
        let dir = file("dir", "[]").parent().unwrap().to_path_buf();
        assert_eq!(count_in(&dir), None, "a directory is not a list");
    }
}
