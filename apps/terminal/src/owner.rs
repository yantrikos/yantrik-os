//! Whose a shell is (#1124, round 5, finding 7).
//!
//! A tab a Mind opens is that Mind's: another Mind's `run`, `send_input` and `describe` must not
//! reach its keys, its screen or its history. The key is a hash of the agent token the shell
//! already verified for the call; the token itself is never stored.

use std::hash::{Hash, Hasher};

/// A Mind, as the shell's token check named it for one call.
pub type Owner = u64;

/// The Mind whose token the call being handled carries, if it carries one.
pub fn of_caller() -> Option<Owner> {
    yantrik_app::control::agent_token().map(|t| of_token(&t))
}

pub fn of_token(token: &str) -> Owner {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut h);
    h.finish()
}

/// What a Mind is told when its call came from a harness that did not say which agent it is for.
pub const UNKNOWN_PROGRAM: &str = "This call came from an agent harness (the MCP bridge) that did not carry its agent identity, \
    so it is an unknown program, not the person, and an unknown program types into no Terminal tab. \
    Nothing was sent. Run it with `shell.agent_run`, or start the harness with its agent token.";

/// Whether the walked ancestry of a caller holds the MCP bridge (`yos-mcp`), which only a harness
/// ever starts. Matches the basename of the executable, or of any of the first three words of a
/// command line (`python3 -u /opt/yos-mcp`, `env python3 /opt/yos-mcp`), as `peer_identity` shortens
/// it; a later argument that says `yos-mcp` decides nothing.
pub fn has_mcp_bridge(chain: &[yantrik_ipc_transport::peer_identity::ProcessFacts]) -> bool {
    use yantrik_ipc_transport::peer_identity::basename;
    chain.iter().any(|f| {
        basename(&f.exe) == "yos-mcp" || f.short_cmdline.split_whitespace().take(3).any(|t| basename(t) == "yos-mcp")
    })
}

/// Who a call with no agent token is from, as far as the OS can tell (#1685).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The person's own program: a process outside every harness unit and without the bridge above it.
    Person,
    /// A harness: its cgroup is a harness unit, or `yos-mcp` is among its ancestors.
    Harness,
    /// Nothing could be established (the pid is gone, its cgroup cannot be read, not Linux).
    Unknown,
}

impl Standing {
    pub fn is_the_person(self) -> bool {
        self == Standing::Person
    }
}

/// The standing of the process `pid`, reading `proc` for its cgroup and `chain` for its ancestry.
pub fn standing_of(proc: &std::path::Path, pid: i32, chain: impl FnOnce(i32) -> Vec<yantrik_ipc_transport::peer_identity::ProcessFacts>) -> Standing {
    use yantrik_ipc_transport::peer_unit::pid_in_harness_unit;
    match pid_in_harness_unit(proc, pid) {
        Some(true) => Standing::Harness,
        None => Standing::Unknown,
        Some(false) if has_mcp_bridge(&chain(pid)) => Standing::Harness,
        Some(false) => Standing::Person,
    }
}

/// A call with no agent token that is not from the person: from a harness, or from a caller that
/// could not be identified. The OS used to take both for the person; they are an unknown program.
/// A call with no caller at all (the window's own, in this process) is the person's.
pub fn is_harness_without_token() -> bool {
    if yantrik_app::control::agent_token().is_some() {
        return false;
    }
    let Some(caller) = yantrik_app::control::caller() else { return false };
    !standing_of(std::path::Path::new("/proc"), caller.pid, yantrik_ipc_transport::peer_identity::walk).is_the_person()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_ipc_transport::peer_identity::ProcessFacts;

    fn facts(exe: &str, cmd: &str) -> ProcessFacts {
        ProcessFacts { pid: 1, exe: exe.into(), short_cmdline: cmd.into(), started: 0 }
    }

    #[test]
    fn a_chain_with_the_mcp_bridge_is_a_harness() {
        let chain = [facts("/usr/bin/python3", "python3 /usr/bin/yos act terminal run"), facts("/usr/bin/python3", "python3 /opt/yos-mcp")];
        assert!(has_mcp_bridge(&chain));
        assert!(has_mcp_bridge(&[facts("/usr/bin/python3", "python3 -u /opt/yos-mcp")]), "a flag before the script");
        assert!(has_mcp_bridge(&[facts("/usr/bin/env", "env python3 /opt/yos-mcp --x")]), "behind env");
    }

    #[test]
    fn the_persons_own_yos_is_not() {
        assert!(!has_mcp_bridge(&[facts("/usr/bin/python3", "python3 /usr/bin/yos act terminal run"), facts("/bin/bash", "bash")]));
        assert!(!has_mcp_bridge(&[facts("/usr/bin/python3", "python3 /usr/bin/yos act notes append text=yos-mcp")]));
    }

    fn proc_with(tag: &str, pid: i32, cgroup: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("yos1685-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(pid.to_string())).unwrap();
        if let Some(text) = cgroup {
            std::fs::write(dir.join(pid.to_string()).join("cgroup"), text).unwrap();
        }
        dir
    }

    #[test]
    fn standing_follows_the_cgroup_and_fails_closed() {
        let none = |_| Vec::new();
        let hermes = proc_with("h", 5, Some("0::/system.slice/hermes-gateway.service\n"));
        assert_eq!(standing_of(&hermes, 5, none), Standing::Harness, "a harness unit, whatever the process is called");
        let person = proc_with("p", 5, Some("0::/user.slice/user-1000.slice/session-2.scope\n"));
        assert_eq!(standing_of(&person, 5, none), Standing::Person);
        assert_eq!(standing_of(&person, 5, |_| vec![facts("/usr/bin/python3", "python3 /opt/yos-mcp")]), Standing::Harness, "the bridge above");
        assert_eq!(standing_of(&person, 6, none), Standing::Unknown, "the pid is gone");
        let unreadable = proc_with("u", 5, None);
        assert_eq!(standing_of(&unreadable, 5, none), Standing::Unknown, "no cgroup file");
        assert_eq!(standing_of(&person, 0, none), Standing::Unknown, "no pid");
    }
}
