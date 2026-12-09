//! The sampling parameters a model's provider refused, by `<account>/<model>`, kept next to
//! `gateway-day.json` so a restart does not pay the refused first call again (#1566). Parameter
//! names only: nothing of a call's content, and a name that is not one of
//! [`yantrik_ml::refusal::SAMPLING_PARAMETERS`] is not loaded.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LockResult, Mutex, MutexGuard};

use yantrik_ml::refusal::SAMPLING_PARAMETERS;

/// What is remembered: `<account>/<model>` to the parameters it refuses.
pub type Refused = HashMap<String, Vec<&'static str>>;

/// The refused set, in memory and (when it has a path) in a file.
#[derive(Default)]
pub struct Remembered {
    map: Mutex<Refused>,
    path: Option<PathBuf>,
}

impl Remembered {
    /// Starts from the file at `path` (empty when it is missing or unreadable) and writes it back
    /// whenever [`Self::save`] is called.
    pub fn with_state(path: PathBuf) -> Remembered {
        Remembered { map: Mutex::new(load(&path)), path: Some(path) }
    }

    pub fn lock(&self) -> LockResult<MutexGuard<'_, Refused>> {
        self.map.lock()
    }

    /// Written whole and renamed into place, readable by the person alone.
    pub fn save(&self, refused: &Refused) {
        let Some(path) = &self.path else { return };
        let write = || -> std::io::Result<()> {
            use std::io::Write as _;
            use std::os::unix::fs::OpenOptionsExt as _;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let text = serde_json::to_vec(refused).map_err(std::io::Error::other)?;
            let tmp = path.with_extension("tmp");
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp)?;
            f.write_all(&text)?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            tracing::warn!(error = %e, "the gateway's refused parameters were not written");
        }
    }
}

fn load(path: &Path) -> Refused {
    let Ok(text) = std::fs::read(path) else { return Refused::new() };
    let Ok(saved) = serde_json::from_slice::<HashMap<String, Vec<String>>>(&text) else { return Refused::new() };
    saved
        .into_iter()
        .take(crate::refused_param::MOST_REMEMBERED)
        .map(|(model, names)| (model, SAMPLING_PARAMETERS.iter().copied().filter(|p| names.iter().any(|n| n == p)).collect::<Vec<_>>()))
        .filter(|(_, params)| !params.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gateway-refused-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("gateway-refused.json")
    }

    #[test]
    fn what_was_refused_is_there_after_a_restart() {
        let p = path("restart");
        let first = Remembered::with_state(p.clone());
        let mut m = first.lock().unwrap();
        m.insert("openai/o4".into(), vec!["temperature", "top_p"]);
        first.save(&m);
        drop(m);
        let second = Remembered::with_state(p);
        assert_eq!(second.lock().unwrap().get("openai/o4"), Some(&vec!["temperature", "top_p"]));
    }

    #[test]
    fn a_missing_or_garbled_file_is_an_empty_set_and_unknown_names_are_not_loaded() {
        assert!(Remembered::with_state(path("missing")).lock().unwrap().is_empty());
        let p = path("garbled");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "not json").unwrap();
        assert!(Remembered::with_state(p.clone()).lock().unwrap().is_empty());
        std::fs::write(&p, r#"{"a/m":["temperature","model","messages"],"a/n":["max_tokens"]}"#).unwrap();
        let r = Remembered::with_state(p);
        let m = r.lock().unwrap();
        assert_eq!(m.get("a/m"), Some(&vec!["temperature"]));
        assert!(!m.contains_key("a/n"));
    }

    #[test]
    fn with_no_path_nothing_is_written() {
        let r = Remembered::default();
        let mut m = r.lock().unwrap();
        m.insert("a/m".into(), vec!["top_p"]);
        r.save(&m);
    }
}
