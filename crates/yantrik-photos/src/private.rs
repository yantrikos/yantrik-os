//! The library's own files are private to the person: its folder 0700 and the index 0600. Together
//! they list every picture path the person has.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Make `dir` (and what is above it, if missing) and set it to 0700. Best effort: logged, never fatal.
pub fn dir(dir: &Path) {
    let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    let set = made.and_then(|()| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)));
    if let Err(e) = set {
        tracing::warn!(error = %e, folder = %dir.display(), "Could not make the folder private");
    }
}

/// Make sure `file` exists with mode 0600 (an existing one is tightened to it).
pub fn file(file: &Path) {
    let made = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file);
    let set = made.and_then(|_| std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)));
    if let Err(e) = set {
        tracing::warn!(error = %e, file = %file.display(), "Could not make the file private");
    }
}
