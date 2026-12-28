//! The program under test, a directory of its own for each test, and the prompts that stand in for
//! plymouth and the console's askpass.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const UUID: &str = "0f0e1d2c-3b4a-4958-8776-655443322110";
pub const KEYSCRIPT: &str = "/usr/lib/yantrik/boot-unlock/askpass";

pub struct Scene {
    pub dir: PathBuf,
}

impl Scene {
    /// A run directory (0700) with the `asked`-style mark, and an initramfs root whose crypttab names `uuid`.
    pub fn new(name: &str, uuid: Option<&str>) -> Scene {
        let dir = std::env::temp_dir().join(format!("boot-key-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::fs::create_dir_all(dir.join("initrd/cryptroot")).unwrap();
        std::fs::set_permissions(dir.join("run"), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        if let Some(uuid) = uuid {
            let line = format!("yantrik-root UUID={uuid} none luks,initramfs,keyscript={KEYSCRIPT}\n");
            std::fs::write(dir.join("initrd/cryptroot/crypttab"), line).unwrap();
        }
        std::fs::write(dir.join("run/boot-key.try"), b"").unwrap();
        Scene { dir }
    }

    pub fn run(&self) -> PathBuf {
        self.dir.join("run")
    }

    pub fn mark(&self) -> PathBuf {
        self.run().join("boot-key.try")
    }

    /// A prompt that prints `bytes` and exits with `code`.
    pub fn prompt(&self, bytes: &[u8], code: i32) -> Vec<String> {
        let file = self.dir.join("typed.bin");
        std::fs::write(&file, bytes).unwrap();
        vec!["sh".into(), "-c".into(), format!("cat '{}'; exit {code}", file.display())]
    }

    pub fn command(&self, prompt: &[String]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_boot-key"));
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("YANTRIK_UNLOCK_RUN", self.run())
            .env("YANTRIK_UNLOCK_INITRD", self.dir.join("initrd"))
            .arg("--")
            .args(prompt)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        c
    }

    /// The key file the child leaves, once it has: its text, waiting up to `ms`.
    pub fn key_new(&self, ms: u64) -> Option<String> {
        let path = self.run().join("key.new");
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            if let Ok(text) = std::fs::read_to_string(&path) {
                if text.len() == 65 {
                    return Some(text);
                }
            }
            if Instant::now() > end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn child_pid(&self) -> Option<i32> {
        std::fs::read_to_string(self.run().join("child.pid")).ok()?.trim().parse().ok()
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if let Some(pid) = self.child_pid() {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What the program printed, until its standard output ends, and when that was.
pub struct Run {
    pub out: Vec<u8>,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub ended_after: Duration,
    pub eof_after: Duration,
}

pub fn run(mut cmd: Command) -> Run {
    let start = Instant::now();
    let mut child: Child = cmd.spawn().unwrap();
    let mut out = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    let eof_after = start.elapsed();
    let status = child.wait().unwrap();
    use std::os::unix::process::ExitStatusExt;
    Run { out, code: status.code(), signal: status.signal(), ended_after: start.elapsed(), eof_after }
}

pub fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat.rsplit(')').next().is_some_and(|rest| !rest.trim_start().starts_with('Z')),
        Err(_) => false,
    }
}

pub fn wait_gone(pid: i32, ms: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while alive(pid) {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

pub fn write_to(path: &Path, bytes: &[u8]) {
    std::fs::File::create(path).unwrap().write_all(bytes).unwrap();
}
