//! The receipt of one import (#1448): "what the owner confirmed", the fourth record.
//!
//! One JSON line per import in the door's `receipts.jsonl`, appended and never rewritten. It is a
//! file of its own: not the manifest (what the door was made from), not `work/` (what changed
//! inside) and not the card (what the person chose); the epic keeps the four records apart so one
//! cannot vouch for another. What this one holds is what the importer saw with its own eyes: the
//! real file's hash before, and the hash of the real file read back after the rename.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub const FILE: &str = "receipts.jsonl";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub door: String,
    pub file: String,
    pub real_path: String,
    pub hunk: String,
    /// The exact lines taken out and put in, each with its line ending.
    pub old_lines: Vec<String>,
    pub new_lines: Vec<String>,
    /// The real file's sha256 just before the write; empty if it could not be read.
    pub sha256_before: String,
    /// The real file's sha256 read back after the write; empty if nothing was written.
    pub sha256_after: String,
    /// When, as UTC `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    /// The id of the card the person pressed Allow on; `None` when no card was asked (full bypass).
    pub request_id: Option<String>,
    pub ok: bool,
    /// Why it failed; `None` when `ok`.
    pub reason: Option<String>,
    /// Something the import did that the person should know although it went through: the
    /// real file was replaced and read back right, but the folder could not be synced after the
    /// rename, so the new file may not survive a power cut. `None` when there is nothing to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Append one line. Called only once the outcome is known: after the re-read for a success, and
/// after the refusal for a failure. The file is the person's alone (0600) and a link in its place
/// is refused.
pub fn append(door_dir: &Path, receipt: &Receipt) -> Result<(), String> {
    let mut line = serde_json::to_string(receipt).map_err(|e| e.to_string())?;
    line.push('\n');
    let path = door_dir.join(FILE);
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(line.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Every receipt of the door, oldest first. A line that is not a receipt is an error, not skipped.
pub fn read_all(door_dir: &Path) -> Result<Vec<Receipt>, String> {
    let path = door_dir.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", path.display())))
            .collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Now, as UTC text. (No time crate: the receipt needs one fixed format and nothing else.)
pub fn now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    utc(secs)
}

/// Seconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ` (proleptic Gregorian, after Hinnant's
/// `civil_from_days`).
pub fn utc(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_utc_text() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(utc(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
