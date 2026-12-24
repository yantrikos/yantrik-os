//! How many mail accounts the email service keeps, read from its own file and nothing else (#1864).
//!
//! The Settings row "Start work from my mail" has to say "Add a mail account in Email first" while the mail
//! sense is off, and the shell makes no call to the mail service while it is off. So the count comes from
//! the file the service keeps (`email.json`, a JSON list of accounts), read locally by this one function.
//! It returns a number and **nothing else**: no address, no server and no field of a record leaves it
//! (each record is skipped, never deserialized into anything).
//!
//! `None` is "not known": the file is absent, cannot be read, or is not a list. It is never read as zero.

use std::path::{Path, PathBuf};

/// Where the service reads its accounts from: `YANTRIK_EMAIL_CONFIG` when set, else
/// `~/.config/yantrik/email.json` (the service's own rule).
pub fn path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("YANTRIK_EMAIL_CONFIG") {
        return PathBuf::from(explicit);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join(".config/yantrik/email.json")
}

/// How many records the file at `file` holds. `None` when it is absent, unreadable or not a list.
pub fn count_in(file: &Path) -> Option<usize> {
    let bytes = std::fs::read(file).ok()?;
    let list: Vec<serde::de::IgnoredAny> = serde_json::from_slice(&bytes).ok()?;
    Some(list.len())
}

/// [`count_in`] for the service's own file.
pub fn count() -> Option<usize> {
    count_in(&path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mail-accounts-on-file-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("email.json");
        std::fs::write(&f, body).unwrap();
        f
    }

    #[test]
    fn counts_records_and_reads_nothing_of_them() {
        assert_eq!(count_in(&file("two", r#"[{"id":"a","email":"x@example.org","imap_server":"s"},{"anything":[1,2,{"k":null}]}]"#)), Some(2));
        assert_eq!(count_in(&file("zero", "[]")), Some(0));
    }

    #[test]
    fn absent_unreadable_and_not_a_list_are_not_known() {
        assert_eq!(count_in(Path::new("/nonexistent/dir/email.json")), None);
        assert_eq!(count_in(&file("empty", "")), None);
        assert_eq!(count_in(&file("object", r#"{"accounts":[{}]}"#)), None);
        assert_eq!(count_in(&file("junk", "[{")), None);
        let dir = file("dir", "[]").parent().unwrap().to_path_buf();
        assert_eq!(count_in(&dir), None, "a directory is not a list");
    }
}
