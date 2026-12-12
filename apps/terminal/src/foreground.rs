//! Whether a shell's terminal has a job in front of it, asked of the pty itself.
//!
//! The terminal's controlling pty knows which process group owns it: the shell's own at the
//! prompt, the job's while a command runs. That holds however the command started (typed, pasted,
//! sent by `send_input`, or the `run` act), which a `/proc` probe on a worker only learns when
//! something marks the tab due. One `tcgetpgrp` is a single non-blocking ioctl, cheap enough for
//! the UI thread.
use std::{
    os::fd::RawFd,
    sync::{
        atomic::{AtomicI32, Ordering},
        Mutex,
    },
};

/// The pty master's descriptor, lent by the session's worker, which owns it. The worker calls
/// [`Tty::release`] before it closes the master, so a descriptor number reused later is never
/// asked; the lock is held across the ioctl for the same reason.
pub struct Tty {
    master: Mutex<Option<RawFd>>,
    /// The shell's own process group once it is known (0 until then).
    shell: AtomicI32,
    /// The shell is a child of the program the session started (`bwrap`), not that program.
    wrapped: bool,
}

impl Tty {
    pub fn new(master: RawFd, wrapped: bool) -> Self {
        Self { master: Mutex::new(Some(master)), shell: AtomicI32::new(0), wrapped }
    }

    /// The master is about to close: stop answering.
    pub fn release(&self) {
        *self.master.lock().unwrap() = None;
    }

    /// The process group in front of the terminal, if the master is still open.
    pub fn foreground(&self) -> Option<i32> {
        let held = self.master.lock().unwrap();
        // SAFETY: the descriptor is open while it is in the slot (the worker empties the slot
        // before dropping the master), and the lock keeps it so for the call.
        let group = unsafe { libc::tcgetpgrp((*held)?) };
        (group > 0).then_some(group)
    }

    /// The shell has spoken: learn its process group. A shell started directly leads its own
    /// group, which is `leader` (the pid the session started), so there is nothing to learn. One
    /// started through a wrapper makes a group of its own, so it is the first group in front that
    /// is not the wrapper's. The first byte read is no proof: when a Mind's `run` arrives before
    /// the shell's first prompt, the pty echoes it while the wrapper's group is still in front,
    /// and taking that group would show the tab busy for good (round 7, finding 6).
    pub fn note_shell(&self, leader: u32) {
        if !self.wrapped || self.shell.load(Ordering::Acquire) != 0 {
            return;
        }
        if let Some(group) = self.foreground().and_then(|g| Self::shell_group(leader, g)) {
            self.shell.store(group, Ordering::Release);
        }
    }

    /// Behind a wrapper, the group to remember as the shell's given the one in front: any but
    /// the wrapper's own.
    pub(crate) fn shell_group(leader: u32, in_front: i32) -> Option<i32> {
        (in_front != leader as i32).then_some(in_front)
    }

    /// Whether something other than the shell's own group is in front. Before the shell has
    /// spoken, its group is taken to be `leader`, the pid the session started.
    ///
    /// A background job (`sleep 100 &`) does not count: its group is not in front, the shell's is
    /// again, and the shell is free to take input. Only a job the shell is waiting on is work in
    /// flight.
    pub fn job_in_front(&self, leader: u32) -> bool {
        let shell = match self.shell.load(Ordering::Acquire) {
            0 => leader as i32,
            group => group,
        };
        self.foreground().is_some_and(|group| group != shell)
    }
}

/// Interactive agent programs: a person's own agent sessions, which act on what is typed to them.
const AGENT_PROGRAMS: &[&str] = &["claude", "codex", "aider", "gemini", "opencode", "goose", "hermes", "cursor-agent", "amp", "crush", "qwen"];

/// Whether this program name (`comm`) is one of the interactive agents.
pub fn is_agent_program(comm: &str) -> bool {
    let name = comm.trim().rsplit('/').next().unwrap_or("");
    AGENT_PROGRAMS.iter().any(|a| name.eq_ignore_ascii_case(a))
}

/// Whether one process is an interactive agent, by its `comm`, the basename of its argv[0], or the
/// basename of its argv[1] (`node …/claude`, `npx codex`, `uv run aider`, `python3 …/aider`).
pub fn is_agent_process(comm: &str, cmdline: &[u8]) -> Option<String> {
    let mut words = cmdline.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned());
    let (arg0, arg1) = (words.next(), words.next());
    [Some(comm.to_string()), arg0, arg1].into_iter().flatten().find(|n| is_agent_program(n)).map(|n| n.trim().rsplit('/').next().unwrap_or("").to_string())
}

/// What is in front of a shell's terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Front {
    /// Nothing but the shell.
    Shell,
    /// A job, named by its leader's `comm`; `agent` is set when any member of its group is an agent.
    Job { name: String, agent: Option<String> },
    /// A job is in front and its name could not be read.
    Unreadable,
}

/// The processes of group `group`: each one's `comm` and raw `cmdline`, as `/proc` gives them.
pub fn group_members(proc: &std::path::Path, group: i32) -> Vec<(String, Vec<u8>)> {
    let Ok(dir) = std::fs::read_dir(proc) else { return Vec::new() };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|e| {
            let path = e.path();
            let stat = std::fs::read_to_string(path.join("stat")).ok()?;
            // `pid (comm) S ppid pgrp ...`: the group is the third field after the closing paren.
            let rest = stat.rsplit_once(')')?.1.split_whitespace().collect::<Vec<_>>();
            (rest.get(2)?.parse::<i32>().ok()? == group).then_some(())?;
            let comm = std::fs::read_to_string(path.join("comm")).ok()?.trim().to_string();
            Some((comm, std::fs::read(path.join("cmdline")).unwrap_or_default()))
        })
        .collect()
}

/// The front, from the members of the group in front (the leader's `comm` first when known).
pub fn front_of(members: &[(String, Vec<u8>)], leader_comm: Option<&str>) -> Front {
    let agent = members.iter().find_map(|(comm, cmd)| is_agent_process(comm, cmd));
    match (leader_comm.map(str::to_string).or_else(|| members.first().map(|m| m.0.clone())), agent) {
        (None, None) => Front::Unreadable,
        (name, agent) => Front::Job { name: name.or_else(|| agent.clone()).unwrap_or_default(), agent },
    }
}

impl Tty {
    /// What is in front of this terminal, if a job other than the shell is.
    pub fn front(&self, leader: u32) -> Front {
        if !self.job_in_front(leader) {
            return Front::Shell;
        }
        let Some(group) = self.foreground() else { return Front::Unreadable };
        let proc = std::path::Path::new("/proc");
        let leader_comm = std::fs::read_to_string(proc.join(group.to_string()).join("comm")).ok().map(|s| s.trim().to_string());
        front_of(&group_members(proc, group), leader_comm.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::{front_of, is_agent_process, is_agent_program, Front, Tty};

    fn cmd(words: &[&str]) -> Vec<u8> {
        words.iter().flat_map(|w| w.bytes().chain([0])).collect()
    }

    #[test]
    fn an_agent_is_known_by_comm_argv0_or_argv1() {
        assert_eq!(is_agent_process("claude", &[]).as_deref(), Some("claude"));
        assert_eq!(is_agent_process("node", &cmd(&["node", "/usr/lib/node_modules/.bin/claude", "--x"])).as_deref(), Some("claude"));
        assert_eq!(is_agent_process("npm", &cmd(&["npx", "codex"])).as_deref(), Some("codex"));
        assert_eq!(is_agent_process("python3", &cmd(&["python3", "/home/p/.local/bin/aider"])).as_deref(), Some("aider"));
        assert_eq!(is_agent_process("sh", &cmd(&["/opt/x/goose", "run"])).as_deref(), Some("goose"));
        assert_eq!(is_agent_process("vim", &cmd(&["vim", "claude.txt"])), None, "an argument is not a program");
        assert_eq!(is_agent_process("python3", &cmd(&["python3", "-m", "aider"])), None, "only argv[0] and argv[1]");
    }

    #[test]
    fn the_whole_group_is_read_not_only_its_leader() {
        let members = vec![("sh".to_string(), cmd(&["sh", "-c", "x"])), ("node".to_string(), cmd(&["node", "/x/bin/claude"]))];
        assert_eq!(front_of(&members, Some("sh")), Front::Job { name: "sh".into(), agent: Some("claude".into()) });
        assert_eq!(front_of(&members[..1], Some("sh")), Front::Job { name: "sh".into(), agent: None });
        assert_eq!(front_of(&[], None), Front::Unreadable, "nothing could be read");
    }

    #[test]
    fn agent_programs_are_known_by_name() {
        assert!(is_agent_program("claude"));
        assert!(is_agent_program("/usr/bin/Codex"));
        assert!(!is_agent_program("vim") && !is_agent_program("cargo"));
    }

    /// Round 7, finding 6: behind a wrapper (leader 100), the echo of an early `run` shows the
    /// wrapper's group in front, and only a group of the shell's own is learned.
    #[test]
    fn only_a_group_other_than_the_wrappers_is_learned_as_the_shells() {
        assert_eq!(Tty::shell_group(100, 100), None);
        assert_eq!(Tty::shell_group(100, 140), Some(140));
    }
}
