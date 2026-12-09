//! The dev entry point for doors (slice 1): for tests and the machine's leak test only. Nothing
//! in the shell calls it.
//!
//! ```text
//! door-dev open FILE...        make a door on the files, start its compositor and both apps,
//!                              print `door <id> <dir>` and `ready`, and run until SIGTERM/SIGINT
//!                              or end of input; then stop every process by pid, keep the files
//! door-dev exec ID -- CMD...   run CMD in that open door's sandbox: the same bwrap arguments the
//!                              apps get. What the leak test probes from. Its stdin is empty and
//!                              its output is piped through, never the caller's terminal.
//! ```
//!
//! `--tool-dirs A:B` (before the subcommand) changes where `bwrap` is looked for; the leak test
//! points it at an empty folder to check that a machine without bwrap runs nothing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use yantrik_door::launch;
use yantrik_door::Door;
use yantrik_sandbox::TOOL_DIRS;

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

fn main() -> std::process::ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut dirs: Vec<String> = TOOL_DIRS.iter().map(|d| d.to_string()).collect();
    if args.first().is_some_and(|a| a == "--tool-dirs") && args.len() >= 2 {
        dirs = args[1].split(':').map(String::from).collect();
        args.drain(..2);
    }
    let dirs: Vec<&str> = dirs.iter().map(String::as_str).collect();
    let result = match args.first().map(String::as_str) {
        Some("open") => open(&args[1..], &dirs),
        Some("exec") => exec(&args[1..], &dirs),
        _ => Err("usage: door-dev [--tool-dirs DIRS] open FILE... | exec ID -- CMD...".to_string()),
    };
    match result {
        Ok(code) => std::process::ExitCode::from(code),
        Err(e) => {
            eprintln!("door-dev: {e}");
            std::process::ExitCode::from(2)
        }
    }
}

fn open(files: &[String], dirs: &[&str]) -> Result<u8, String> {
    let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
    let mut open = launch::open(&files, dirs)?;
    println!("door {} {}", open.door.id, open.door.dir.display());
    for (name, pid) in open.pids() {
        println!("pid {name} {pid}");
    }
    println!("ready");
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as libc::sighandler_t);
    }
    while !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    open.close();
    println!("closed; the files are kept in {}", open.door.dir.display());
    Ok(0)
}

fn exec(args: &[String], dirs: &[&str]) -> Result<u8, String> {
    let (id, rest) = args.split_first().ok_or("exec needs a door id")?;
    let words = rest
        .strip_prefix(&["--".to_string()])
        .ok_or("exec ID -- CMD...")?;
    let (program, words) = words.split_first().ok_or("exec needs a command")?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{id:?} is not a door id"));
    }
    // Refused before anything runs, exactly as for an app.
    let bwrap = launch::require_bwrap(dirs)?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("no $HOME")?;
    let door = Door::load(&Door::root_for(&home).join(id))?;
    let wayland = launch::wayland_of(&door)?;
    // Never the caller's terminal (L1, #1444): a program in the sandbox could write escape
    // sequences to it or change its settings. Its stdin is empty, its output is captured here and
    // passed on as plain bytes, and it has no tty at all.
    let mut child = launch::spawn_sealed(&door, &bwrap, &wayland, &[], program, words, |c| {
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
    })?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let copy = |from: Option<Box<dyn std::io::Read + Send>>,
                to: fn() -> Box<dyn std::io::Write>| {
        std::thread::spawn(move || {
            if let Some(mut from) = from {
                let _ = std::io::copy(&mut from, &mut to());
            }
        })
    };
    let a = copy(
        out.map(|o| Box::new(o) as _),
        || Box::new(std::io::stdout()),
    );
    let b = copy(
        err.map(|e| Box::new(e) as _),
        || Box::new(std::io::stderr()),
    );
    let status = child.wait().map_err(|e| e.to_string())?;
    let _ = (a.join(), b.join());
    Ok(status.code().unwrap_or(1) as u8)
}
