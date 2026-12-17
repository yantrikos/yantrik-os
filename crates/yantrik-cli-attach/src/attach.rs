//! The press, and Take back.

use std::path::Path;

use crate::agent::Agent;
use crate::config::{self, Added, Servers};
use crate::registry::{self, Registry};

/// What the press needs beyond the home directory.
pub struct Spec<'a> {
    pub home: &'a Path,
    /// The YantrikDB file the person's other harnesses use.
    pub db: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub agent: Agent,
    /// What happened to each server.
    pub servers: Vec<(&'static str, Added)>,
}

/// The press. Order matters for what a failure leaves: the config is written first, because a
/// broken file stops everything with nothing changed; the identity is minted only after, and a
/// failure to keep it undoes the config, so a half-attached agent is not left behind.
///
/// Pressing again mints a new token, and the old one stops working.
pub fn attach(agent: Agent, reg: &Registry, spec: &Spec) -> Result<Outcome, String> {
    let token_file = registry::token_path(agent, spec.home);
    let servers = Servers::standard(spec.db, token_file.clone());
    let token = registry::mint()?;
    let was_attached = config::is_attached(agent, spec.home);
    // A `yos` of the person's own is never overwritten, so the bridge would never be told where its
    // identity is: that is said before anything exists, not after a success that is not one.
    let planned = config::plan(agent, spec.home, &servers).map_err(|e| e.to_string())?;
    if planned.iter().any(|(n, how)| *n == config::YOS && *how == Added::Kept) {
        return Err(format!(
            "{} already has a `yos` server of your own. It was not changed and no identity was given, because that server would never use it. Rename or remove it, then press again.",
            agent.name()
        ));
    }
    let done = config::add(agent, spec.home, &servers).map_err(|e| e.to_string())?;
    let kept = |r: Result<(), String>| {
        r.map_err(|e| {
            if !was_attached {
                let _ = config::remove(agent, spec.home);
            }
            let _ = std::fs::remove_file(&token_file);
            let _ = reg.revoke(agent);
            e
        })
    };
    kept(
        std::fs::create_dir_all(agent.dir(spec.home))
            .and_then(|_| config::write_private(&token_file, &token))
            .map_err(|_| format!("{}'s identity file could not be written; nothing was attached.", agent.name())),
    )?;
    kept(reg.grant(agent, &token))?;
    Ok(Outcome { agent, servers: done })
}

/// Take back. The token stops working first, so a running agent is cut off before any file is
/// touched; then the file, then our MCP entries. A config that will not parse is reported but the
/// token is gone either way.
pub fn take_back(agent: Agent, reg: &Registry, spec: &Spec) -> Result<Vec<&'static str>, String> {
    let mut problems = vec![];
    if let Err(e) = reg.revoke(agent) {
        problems.push(format!("{e}: {} may be believed again after a restart", agent.name()));
    }
    match std::fs::remove_file(registry::token_path(agent, spec.home)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => problems.push(format!("{}'s identity file could not be deleted", agent.name())),
    }
    let gone = match config::remove(agent, spec.home) {
        Ok(g) => g,
        Err(e) => {
            problems.push(e.to_string());
            vec![]
        }
    };
    if problems.is_empty() {
        Ok(gone)
    } else {
        Err(format!("{} is no longer believed right now, but Take back did not finish cleanly: {}.", agent.name(), problems.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn home(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-cli-attach-flow-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_press_mints_an_identity_the_shell_believes_and_take_back_ends_it() {
        for agent in crate::agent::ALL {
            let h = home(agent.id());
            let reg = Registry::memory();
            let spec = Spec { home: &h, db: "/db" };
            assert!(reg.resolve("").is_none());
            attach(agent, &reg, &spec).unwrap();
            let token = fs::read_to_string(registry::token_path(agent, &h)).unwrap();
            assert_eq!(reg.resolve(&token), Some(agent), "accepted as {}", agent.name());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = fs::metadata(registry::token_path(agent, &h)).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o600);
            }
            // The config names the file, never the token.
            let cfg = fs::read_to_string(agent.config_file(&h)).unwrap();
            assert!(!cfg.contains(&token) && cfg.contains(registry::TOKEN_FILE));
            take_back(agent, &reg, &spec).unwrap();
            assert_eq!(reg.resolve(&token), None, "the same token is refused after Take back");
            assert!(!registry::token_path(agent, &h).exists());
            assert!(!config::is_attached(agent, &h));
        }
    }

    #[test]
    fn pressing_again_replaces_the_token_and_one_agents_token_is_not_anothers() {
        let h = home("again");
        let reg = Registry::memory();
        let spec = Spec { home: &h, db: "/db" };
        attach(Agent::Codex, &reg, &spec).unwrap();
        let first = fs::read_to_string(registry::token_path(Agent::Codex, &h)).unwrap();
        attach(Agent::Codex, &reg, &spec).unwrap();
        let second = fs::read_to_string(registry::token_path(Agent::Codex, &h)).unwrap();
        assert_ne!(first, second);
        assert_eq!(reg.resolve(&first), None);
        assert_eq!(reg.resolve(&second), Some(Agent::Codex));
        attach(Agent::Gemini, &reg, &spec).unwrap();
        take_back(Agent::Gemini, &reg, &spec).unwrap();
        assert_eq!(reg.resolve(&second), Some(Agent::Codex), "taking Gemini back leaves Codex");
    }

    #[test]
    fn a_manual_yos_entry_is_reported_before_any_identity_is_given() {
        let h = home("manual");
        let reg = Registry::memory();
        let spec = Spec { home: &h, db: "/db" };
        fs::create_dir_all(Agent::Codex.dir(&h)).unwrap();
        let manual = "[mcp_servers.yos]\ncommand = \"/opt/yantrik/bin/yos-mcp\"\n[mcp_servers.yantrikdb]\ncommand = \"db\"\n";
        fs::write(Agent::Codex.config_file(&h), manual).unwrap();
        let err = attach(Agent::Codex, &reg, &spec).unwrap_err();
        assert!(err.contains("yos") && err.contains("no identity was given"), "{err}");
        assert!(!reg.is_attached(Agent::Codex) && !registry::token_path(Agent::Codex, &h).exists());
        assert_eq!(fs::read_to_string(Agent::Codex.config_file(&h)).unwrap(), manual);
    }

    #[test]
    fn a_revocation_that_cannot_be_saved_is_reported_and_still_denies_now() {
        let h = home("revfail");
        let file = h.join("state/cli-attached.json");
        let reg = Registry::open(file.clone());
        let spec = Spec { home: &h, db: "/db" };
        attach(Agent::Codex, &reg, &spec).unwrap();
        let token = fs::read_to_string(registry::token_path(Agent::Codex, &h)).unwrap();
        // The record can no longer be replaced: a directory sits where the file was.
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let err = take_back(Agent::Codex, &reg, &spec).unwrap_err();
        assert!(err.contains("did not finish cleanly"), "{err}");
        assert_eq!(reg.resolve(&token), None, "denied at once all the same");
    }

    #[test]
    fn a_broken_config_attaches_nothing() {
        let h = home("broken");
        let reg = Registry::memory();
        let spec = Spec { home: &h, db: "/db" };
        fs::create_dir_all(Agent::Codex.dir(&h)).unwrap();
        fs::write(Agent::Codex.config_file(&h), "[[[").unwrap();
        assert!(attach(Agent::Codex, &reg, &spec).is_err());
        assert!(!reg.is_attached(Agent::Codex));
        assert!(!registry::token_path(Agent::Codex, &h).exists());
        assert_eq!(fs::read_to_string(Agent::Codex.config_file(&h)).unwrap(), "[[[");
    }

    #[test]
    fn the_registry_keeps_only_digests_and_survives_a_restart() {
        let h = home("persist");
        let file = h.join("state/cli-attached.json");
        let reg = Registry::open(file.clone());
        let spec = Spec { home: &h, db: "/db" };
        attach(Agent::Claude, &reg, &spec).unwrap();
        let token = fs::read_to_string(registry::token_path(Agent::Claude, &h)).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains(&token), "only the digest is kept");
        assert_eq!(Registry::open(file.clone()).resolve(&token), Some(Agent::Claude));
        take_back(Agent::Claude, &reg, &spec).unwrap();
        assert_eq!(Registry::open(file).resolve(&token), None);
    }
}
