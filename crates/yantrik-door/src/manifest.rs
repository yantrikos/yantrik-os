//! What a door was made from: for each file its real path, its sha256 at copy time and its size.
//! Slice 2's importer compares the work copy against this to say what changed, so it is written
//! once, at the copy, and never edited.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The manifest's file name, in the door's directory.
pub const FILE: &str = "manifest.json";

/// One file the door was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The name of the copies in `start/` and `work/`.
    pub name: String,
    /// Where the original is, as the door found it (symlinks resolved in its folders).
    pub real_path: PathBuf,
    /// The sha256 of the bytes that were copied, lowercase hex.
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub files: Vec<Entry>,
}

impl Manifest {
    pub const VERSION: u32 = 1;

    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let file = dir.join(FILE);
        std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))
    }

    pub fn read(dir: &Path) -> Result<Manifest, String> {
        let file = dir.join(FILE);
        let text =
            std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_reads_back_as_it_was_written() {
        let dir = std::env::temp_dir().join(format!("door-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m = Manifest {
            version: Manifest::VERSION,
            id: "ab".into(),
            files: vec![Entry {
                name: "a.txt".into(),
                real_path: "/home/p/a.txt".into(),
                sha256: "00".into(),
                size: 3,
            }],
        };
        m.write(&dir).unwrap();
        assert_eq!(Manifest::read(&dir).unwrap(), m);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
