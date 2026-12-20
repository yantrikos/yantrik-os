//! Opening may race startup of the data mount. The host serializes retries.
//! Never substitute an in-memory journal or discard inputs on a failed open.
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

use yantrik_harness::run_store::OpenError;

use super::*;

const RETRY: &str = "Could not open message storage. Check disk space and write access, then send again.";
const PRIVATE: &str = "The turn-inputs folder must belong to your account and be private (0700). Fix its permissions and send again.";

pub(super) struct Owner {
    dir: PathBuf,
    opened: OnceLock<(Vault, Arc<RunStore>)>,
    dirty: AtomicBool,
    notice: Mutex<Option<String>>,
}

impl Owner {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir, opened: OnceLock::new(), dirty: AtomicBool::new(false), notice: Mutex::new(None) }
    }

    pub(super) fn take_notice(&self) -> Option<String> {
        self.notice.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub(super) fn storage(&self) -> Option<(&Vault, &RunStore)> {
        self.opened.get().map(|(v, db)| (v, db.as_ref()))
    }

    pub(super) fn open(&self) -> Result<Arc<RunStore>, String> {
        if let Some((_, db)) = self.opened.get() {
            return Ok(db.clone());
        }
        let root = self.dir.parent().ok_or(RETRY)?;
        fs::create_dir_all(root).map_err(|_| RETRY)?;
        if let Ok(md) = self.dir.symlink_metadata() {
            if !md.is_dir() || md.uid() != unsafe { libc::geteuid() } || md.mode() & 0o777 != 0o700 {
                return Err(PRIVATE.into());
            }
        }
        let path = root.join("runs.db");
        let db = match RunStore::open_checked(&path) {
            Ok(db) => db,
            Err(e) => {
                tracing::warn!(error = ?e, "could not open saved runs");
                match e {
                    OpenError::Unavailable(_) => return Err(RETRY.into()),
                    OpenError::Migration(_) => return Err("Could not upgrade runs.db. Keep the file and check the installed shell version before retrying.".into()),
                    OpenError::Damaged(_) => {
                        let backup = preserve(root, &self.dir)
                            .map_err(|_| "Damaged runs.db. Could not set it aside safely. Check disk space and permissions before retrying.")?;
                        *self.notice.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!(
                            "Saved messages could not be recovered. The damaged runs.db and its queued inputs were set aside in {}. New messages will use a fresh history.",
                            backup.display()
                        ));
                        RunStore::open(&path).map_err(|_| RETRY)?
                    }
                }
            }
        };
        let vault = Vault::open(self.dir.clone(), &db).map_err(|e| {
            if e.kind() == io::ErrorKind::PermissionDenied { PRIVATE } else { RETRY }
        })?;
        let db = Arc::new(db);
        self.opened.set((vault, db.clone())).map_err(|_| RETRY)?;
        Ok(db)
    }

    pub(super) fn track(&self, id: &str) {
        if let Some((vault, _)) = self.storage() {
            vault.submitted(id);
            self.dirty.store(true, Ordering::Release);
        }
    }

    pub(super) fn sweep(&self, retired: bool) {
        if !self.dirty.swap(false, Ordering::AcqRel) && !retired {
            return;
        }
        if let Some((vault, db)) = self.storage() {
            if let Err(e) = vault.sweep(db) {
                self.dirty.store(true, Ordering::Release);
                tracing::warn!(error = %e, "could not retire queued input");
            }
        }
    }
}

// A private, exclusive directory on the same filesystem. Move the database
// last so a partial failure cannot make the next start create an empty one.
fn preserve(root: &Path, inputs: &Path) -> io::Result<PathBuf> {
    let backup = root.join(chrono::Utc::now().format("runs-damaged-%Y%m%d-%H%M%S-%f").to_string());
    let db = root.join("runs.db");
    let mut paths = Vec::new();
    for path in [root.join("runs.db-wal"), root.join("runs.db-shm"), root.join("runs.db-journal"), inputs.to_owned(), db.clone()] {
        match path.symlink_metadata() {
            Ok(md) if md.uid() == unsafe { libc::geteuid() } && (if path == inputs { md.is_dir() } else { md.is_file() && md.nlink() == 1 }) => paths.push(path),
            Err(e) if path != db && e.kind() == io::ErrorKind::NotFound => {}
            _ => return Err(io::ErrorKind::PermissionDenied.into()),
        }
    }
    fs::DirBuilder::new().mode(0o700).create(&backup)?;
    for path in paths {
        fs::rename(&path, backup.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?))?;
    }
    fs::File::open(&backup)?.sync_all()?;
    fs::File::open(root)?.sync_all()?;
    Ok(backup)
}
