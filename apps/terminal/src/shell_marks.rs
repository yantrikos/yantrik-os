//! What the shell's marks tell the Terminal (#1661): where the prompt ends and the command begins,
//! where the shell is, and how each command ended.
//!
//! The shell integration (`deploy/yantrik-os/terminal-shell-integration.bash`) prints OSC 133 `A`
//! (prompt starts), `B` (prompt ends, the command is typed after it), `C` (the command runs) and
//! `D;<status>` (it ended), and OSC 7 (the directory). `vt100` handles none of them itself, so it
//! hands each, once the parser has read the whole sequence, to [`Marks`] as `unhandled_osc`, with
//! the screen as it is at that byte. Nothing is scanned before the parser: the bytes the grid gets
//! are the bytes the shell wrote, and a sequence split over reads is the parser's own state, not
//! a second one here.
//!
//! # What the nonce stops, and what it does not
//!
//! Every mark carries a nonce the Terminal made for this one shell and gave it on an inherited pipe
//! (never in the environment, never in the text of `PS1` or `PS0`), and `Marks` believes only marks
//! that carry it, and only from the phase they belong to. That **stops text that is only printed**: a
//! file shown with `cat` or `less`, `curl` output, a log, `git` output, a remote host's own OSC 133
//! integration over `ssh`, a file a Mind wrote and the person later shows. It **does not stop a
//! program the person runs on purpose**: such a program runs as the person, so it can read the shell
//! (`ptrace` where allowed), type into the pty, or write `history.jsonl` and `~/.bashrc` itself. The
//! nonce is a guard against what is printed, not a boundary against what runs. It is never drawn,
//! logged, described or written to disk.
//!
//! What it learns is small and held in memory only: the phase, the cell where the typed command
//! starts, the directory, the last status, and the commands that ran (drained by `learn.rs`).

use std::path::PathBuf;

use vt100::Screen;

/// The most finished commands held until someone drains them.
const RAN_MOST: usize = 64;
/// The longest command line kept, in characters: a pasted page is no command.
const COMMAND_MOST: usize = 4096;

/// Where the shell is in its cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// No mark has been seen: a shell without the integration, or not yet at its first prompt.
    #[default]
    Unmarked,
    /// The prompt is being drawn.
    Prompt,
    /// The prompt is done and the person is typing.
    Typing,
    /// A command is running.
    Running,
}

/// One command that ran and ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub command: String,
    pub dir: Option<PathBuf>,
    /// `None`: the shell showed its next prompt without saying how it ended.
    pub status: Option<i32>,
    /// A password-style prompt (echo off, line mode) was up while this line was typed.
    pub hidden: bool,
}

#[derive(Default)]
pub struct Marks {
    nonce: Option<String>,
    phase: Phase,
    /// The cell the typed text starts at, and what was on its row before it (the prompt), so a
    /// screen that scrolled while a long line wrapped can be told from one that did not.
    start: Option<(u16, u16, String)>,
    dir: Option<PathBuf>,
    status: Option<i32>,
    hidden: bool,
    running: Option<Ran>,
    ran: Vec<Ran>,
}

impl vt100::Callbacks for Marks {
    fn unhandled_osc(&mut self, screen: &mut Screen, params: &[&[u8]]) {
        match params {
            // `133;<A|B|C>;<nonce>` and `133;D;<status>;<nonce>`.
            [b"133", mark, rest @ ..] => self.mark(screen, mark, rest),
            // `7;<nonce>;<file url>`: a `;` inside a path split it, so it is put back.
            [b"7", nonce, url @ ..] if self.is_ours(nonce) && self.phase != Phase::Running && !url.is_empty() => {
                let joined = url.iter().map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>().join(";");
                self.dir = dir_of(&joined);
            }
            _ => {}
        }
    }
}

impl Marks {
    /// Marks for a shell that was given `nonce`: the only marks believed are those that carry it.
    /// Whatever else is printed to the terminal (a `cat`ed file, a remote host with its own shell
    /// integration) can look like a mark and is ignored. The nonce is never shown, logged or kept.
    pub fn new(nonce: Option<String>) -> Marks {
        Marks { nonce, ..Marks::default() }
    }

    fn is_ours(&self, given: &[u8]) -> bool {
        self.nonce.as_deref().is_some_and(|n| !n.is_empty() && n.as_bytes() == given)
    }

    fn mark(&mut self, screen: &Screen, mark: &[u8], rest: &[&[u8]]) {
        // The nonce is the last parameter of every mark.
        let (Some((nonce, rest)), Some(kind)) = (rest.split_last(), mark.first()) else { return };
        if !self.is_ours(nonce) {
            return;
        }
        match kind {
            b'A' => {
                self.finish(None);
                self.phase = Phase::Prompt;
                self.start = None;
            }
            // Typing and running begin only from a prompt: nothing in the middle of a command is a new one.
            b'B' if self.phase == Phase::Prompt => {
                let (row, col) = screen.cursor_position();
                self.start = Some((row, col, row_text(screen, row, 0, col)));
                self.hidden = false;
                self.phase = Phase::Typing;
            }
            b'C' if self.phase == Phase::Typing => {
                let command = self.typed(screen).unwrap_or_default().trim_end().to_string();
                self.phase = Phase::Running;
                self.running = Some(Ran { command, dir: self.dir.clone(), status: None, hidden: self.hidden });
            }
            b'D' if self.phase == Phase::Running => {
                let status = rest.first().and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| s.parse().ok());
                self.status = status;
                self.finish(status);
                self.phase = Phase::Prompt;
            }
            _ => {}
        }
    }

    fn finish(&mut self, status: Option<i32>) {
        if let Some(mut ran) = self.running.take() {
            ran.status = status;
            if !ran.command.trim().is_empty() {
                if self.ran.len() >= RAN_MOST {
                    self.ran.remove(0);
                }
                self.ran.push(ran);
            }
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The directory the shell last reported (OSC 7).
    pub fn dir(&self) -> Option<&std::path::Path> {
        self.dir.as_deref()
    }

    /// How the last command ended.
    pub fn last_status(&self) -> Option<i32> {
        self.status
    }

    /// The commands that ended since the last call.
    pub fn take_ran(&mut self) -> Vec<Ran> {
        std::mem::take(&mut self.ran)
    }

    /// The terminal's line mode and echo, as the pty says them, while the person is at the prompt:
    /// a line typed with echo off in line mode is a password, and is not kept or suggested from.
    pub fn note_echo(&mut self, line_mode_without_echo: bool) {
        if self.phase == Phase::Typing && line_mode_without_echo {
            self.hidden = true;
        }
    }

    /// Whether a line is being typed that nothing may be made from.
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// The text being typed: the cells from where the command starts to the cursor, a wrapped row
    /// continuing into the next, a wide character once. `None` at no prompt, on the alternate
    /// screen (a full-screen program has the keyboard), or when the screen moved under the line.
    pub fn typed(&self, screen: &Screen) -> Option<String> {
        if self.hidden || screen.alternate_screen() {
            return None;
        }
        let (row, col, prompt) = self.start.as_ref()?;
        let (cursor_row, cursor_col) = screen.cursor_position();
        // The line may have scrolled the screen up: look for the row that still begins with the
        // prompt, at most as far up as the screen went.
        let start_row = (0..=*row)
            .map(|up| row - up)
            .find(|&r| r <= cursor_row && row_text(screen, r, 0, *col) == *prompt)?;
        let mut text = String::new();
        for r in start_row..=cursor_row {
            let from = if r == start_row { *col } else { 0 };
            let to = if r == cursor_row { cursor_col } else { screen.size().1 };
            if r == start_row && to < from {
                return None;
            }
            let mut cells = row_text(screen, r, from, to);
            if r != cursor_row && !screen.row_wrapped(r) {
                if continues(screen, r) {
                    cells.pop();
                } else {
                    cells.push('\n');
                }
            }
            text.push_str(&cells);
        }
        Some(text.chars().take(COMMAND_MOST).collect())
    }
}

/// Whether the line goes on in the next row: the terminal wrapped it, or a wide character did not
/// fit the last cell and moved down, leaving that cell empty.
fn continues(screen: &Screen, row: u16) -> bool {
    let (_, cols) = screen.size();
    screen.row_wrapped(row)
        || (screen.cell(row, cols - 1).is_some_and(|c| !c.has_contents())
            && screen.cell(row + 1, 0).is_some_and(|c| c.is_wide()))
}

/// The cells `from..to` of a row as text: empty cells inside are spaces (so a typed trailing
/// space counts), the second half of a wide character is skipped.
fn row_text(screen: &Screen, row: u16, from: u16, to: u16) -> String {
    let mut out = String::new();
    for col in from..to {
        match screen.cell(row, col) {
            Some(cell) if cell.is_wide_continuation() => {}
            Some(cell) if cell.has_contents() => out.push_str(cell.contents()),
            _ => out.push(' '),
        }
    }
    out
}

/// The folder an OSC 7 `file://host/path` names, percent-decoded. Only an absolute path.
pub fn dir_of(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let raw = path.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = raw.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (raw[i], hex) {
            (b'%', Some(b)) => {
                bytes.push(b);
                i += 3;
            }
            (b, _) => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    path.is_absolute().then_some(path)
}

/// A fresh nonce for one shell: 16 bytes from the OS, as hex. `None` if the OS gave none (then
/// the shell is started without the integration and no mark is believed).
pub fn fresh_nonce() -> Option<String> {
    let mut bytes = [0u8; 16];
    // SAFETY: `bytes` is a live buffer of the length given.
    let got = unsafe { libc::getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
    (got == bytes.len() as isize).then(|| bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether the pty is in line mode with echo off: how a program asks for a password. Read on the
/// master, which shares its terminal settings with the slave.
pub fn password_prompt_up(fd: std::os::fd::RawFd) -> bool {
    // SAFETY: `fd` is the session's open master and `t` is a live `termios`.
    unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(fd, &mut t) == 0 && t.c_lflag & libc::ICANON != 0 && t.c_lflag & libc::ECHO == 0
    }
}

#[cfg(test)]
#[path = "shell_marks_tests.rs"]
mod tests;
