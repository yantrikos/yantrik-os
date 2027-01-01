//! What the person answered to "Search with your Claude account?" (#2121, step 2), kept with the account.
//!
//! `~/.config/yantrik/ai-search-paid.json`, a file of its own. An answer is for one account. Nothing in it, or a file that cannot be read,
//! is "not asked": the question comes again, and no search that costs money is sent before it has been answered. The question comes once
//! per account, in every mode; Settings, where the account is, changes the answer.

use std::path::{Path, PathBuf};

use yantrik_gateway::account_search_price::Consent;

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct File {
    answers: Vec<Answer>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Answer {
    account: String,
    /// `always` or `never`.
    consent: String,
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/ai-search-paid.json")
}

static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn load(path: &Path) -> File {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

/// What `account` answered: not asked, "from now on" or "no".
pub fn answer(path: &Path, account: &str) -> Consent {
    match load(path).answers.iter().find(|a| a.account == account).map(|a| a.consent.as_str()) {
        Some("always") => Consent::Always,
        Some("never") => Consent::Never,
        _ => Consent::Unasked,
    }
}

/// Keep the answer of `account`, replacing an earlier one; `Unasked` takes the answer away (the question comes again).
pub fn set_answer(path: &Path, account: &str, consent: Consent) -> Result<(), String> {
    let _writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = load(path);
    file.answers.retain(|a| a.account != account);
    match consent {
        Consent::Always => file.answers.push(Answer { account: account.into(), consent: "always".into() }),
        Consent::Never => file.answers.push(Answer { account: account.into(), consent: "never".into() }),
        Consent::Unasked => {}
    }
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let part = path.with_extension("json.part");
    std::fs::write(&part, format!("{text}\n")).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&part, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-search-paid-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn nothing_is_not_asked_and_an_answer_is_kept_for_its_account_only() {
        let path = dir().join("p.json");
        assert_eq!(answer(&path, "claude"), Consent::Unasked);
        set_answer(&path, "claude", Consent::Always).unwrap();
        set_answer(&path, "work-claude", Consent::Never).unwrap();
        assert_eq!((answer(&path, "claude"), answer(&path, "work-claude"), answer(&path, "other")), (Consent::Always, Consent::Never, Consent::Unasked));
        set_answer(&path, "claude", Consent::Never).unwrap();
        assert_eq!(answer(&path, "claude"), Consent::Never, "changed in Settings");
        set_answer(&path, "claude", Consent::Unasked).unwrap();
        assert_eq!(answer(&path, "claude"), Consent::Unasked, "asked again");
        assert_eq!(answer(&path, "work-claude"), Consent::Never);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_asked_and_never_a_yes() {
        let path = dir().join("p.json");
        for bytes in [&b"not json"[..], b"{\"answers\":[{\"account\":\"claude\",\"consent\":\"yes please\"}]}", b"{\"answers\":5}"] {
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(answer(&path, "claude"), Consent::Unasked);
        }
    }
}
