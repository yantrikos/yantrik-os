//! The shell owns replayable input until first claim. The run journal knows
//! only an opaque object reference. A session transcript is never a fallback.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use yantrik_harness::run_store::RunStore;

use super::Envelope;

const PREFIX: &str = "shell-v1-";

pub(super) struct Vault {
    dir: PathBuf,
    // Only objects whose acceptance attempt has returned are collectible.
    // Never race a sweep against a stage still waiting to commit.
    objects: Mutex<HashSet<String>>,
}

pub(super) fn withdrawn(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::InvalidData | io::ErrorKind::PermissionDenied)
}

fn valid(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|s| s.len() == 96 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn owner_only(path: &Path, directory: bool) -> io::Result<()> {
    let md = path.symlink_metadata()?;
    if (if directory { md.is_dir() } else { md.is_file() && md.nlink() == 1 })
        && md.uid() == unsafe { libc::geteuid() } && md.mode() & 0o077 == 0
    {
        Ok(())
    } else {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

impl Vault {
    pub(super) fn open(dir: PathBuf, runs: &RunStore) -> io::Result<Self> {
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => File::open(dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        owner_only(&dir, true)?;
        let mut objects = HashSet::new();
        for entry in fs::read_dir(&dir)? {
            let name = entry?.file_name();
            if let Some(id) = name.to_str().filter(|id| valid(id)) {
                objects.insert(id.to_owned());
            }
        }
        let vault = Self { dir, objects: Mutex::new(objects) };
        vault.sweep(runs)?;
        Ok(vault)
    }

    pub(super) fn save(&self, input: &Envelope) -> io::Result<String> {
        owner_only(&self.dir, true)?;
        let bytes = serde_json::to_vec(input)?;
        let id = format!("{PREFIX}{}{:x}", input.key, Sha256::digest(&bytes));
        if !valid(&id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let path = self.dir.join(&id);
        // The name is not published until both the contents and directory are
        // durable. A partial file from a crash is unlinked on the next open.
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        let result = file.write_all(&bytes).and_then(|_| file.sync_all()).and_then(|_| File::open(&self.dir)?.sync_all());
        if let Err(e) = result {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        Ok(id)
    }

    pub(super) fn read(&self, id: &str) -> io::Result<Envelope> {
        if !valid(id) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        owner_only(&self.dir, true)?;
        let path = self.dir.join(id);
        owner_only(&path, false)?;
        let mut file = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if !id.ends_with(&format!("{:x}", Sha256::digest(&bytes))) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData.into())
    }

    pub(super) fn submitted(&self, id: &str) {
        if valid(id) {
            self.objects.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned());
        }
    }

    pub(super) fn sweep(&self, runs: &RunStore) -> io::Result<()> {
        let mut objects = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        if objects.is_empty() {
            return Ok(());
        }
        let queued = runs.queued_inputs().map_err(|_| io::ErrorKind::Other)?;
        let keep: HashSet<_> = queued.iter().map(|(_, id)| id).collect();
        let retired: Vec<_> = objects.iter().filter(|id| !keep.contains(id)).cloned().collect();
        if !retired.is_empty() {
            owner_only(&self.dir, true)?;
            for id in &retired {
                match fs::remove_file(self.dir.join(id)) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
            File::open(&self.dir)?.sync_all()?;
            for id in retired {
                objects.remove(&id);
            }
        }
        Ok(())
    }
}
