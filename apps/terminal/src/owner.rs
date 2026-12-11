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
/// ever starts. Only the first two words of a command line are read, as `peer_identity::is_bridge`
/// does, so an argument that says `yos-mcp` decides nothing.
pub fn has_mcp_bridge(chain: &[yantrik_ipc_transport::peer_identity::ProcessFacts]) -> bool {
    use yantrik_ipc_transport::peer_identity::basename;
    chain.iter().any(|f| {
        basename(&f.exe) == "yos-mcp" || f.short_cmdline.split_whitespace().take(2).any(|t| basename(t) == "yos-mcp")
    })
}

/// A call with no agent token whose caller descends from the MCP bridge (#1685). The OS used to
/// take it for the person; it is an unknown program.
pub fn is_harness_without_token() -> bool {
    if yantrik_app::control::agent_token().is_some() {
        return false;
    }
    let Some(caller) = yantrik_app::control::caller() else { return false };
    has_mcp_bridge(&yantrik_ipc_transport::peer_identity::walk(caller.pid))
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
    }

    #[test]
    fn the_persons_own_yos_is_not() {
        assert!(!has_mcp_bridge(&[facts("/usr/bin/python3", "python3 /usr/bin/yos act terminal run"), facts("/bin/bash", "bash")]));
        assert!(!has_mcp_bridge(&[facts("/usr/bin/python3", "python3 /usr/bin/yos act notes append text=yos-mcp")]));
    }
}
