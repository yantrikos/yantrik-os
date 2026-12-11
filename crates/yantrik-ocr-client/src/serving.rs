use std::path::Path;
use std::process::Command;

use crate::keeper::{IDLE_SECS, READER_MEMORY};

/// The reader as it is started for the desktop: serving, with its address-space ceiling.
pub fn serving(bin: &Path, models: Option<&Path>) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(bin);
    if let Some(models) = models {
        cmd.arg("--models").arg(models);
    }
    cmd.args(["--idle-secs", IDLE_SECS, "--serve"]);
    // SAFETY: setrlimit is async-signal-safe, and nothing else runs between fork and exec here.
    unsafe {
        cmd.pre_exec(|| {
            let limit = libc::rlimit { rlim_cur: READER_MEMORY, rlim_max: READER_MEMORY };
            if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd
}

