//! Which Mind is calling, as a type (#1033): matched on its variant, never on the spelling of a key.

/// A Mind the shell can name, as a type: matched on its variant, never on the spelling of its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// An agent whose token the shell believed.
    Agent(String),
    /// A caller whose ancestry belongs to an attached mind.
    Mind(String),
    /// The built-in companion: every turn of it is this one caller.
    Companion,
}

impl Identity {
    /// The key a rule that tells minds apart stores: `agent:<id>`, `mind:<name>`, `companion`.
    pub fn key(&self) -> String {
        match self {
            Identity::Agent(id) => format!("agent:{id}"),
            Identity::Mind(name) => format!("mind:{name}"),
            Identity::Companion => "companion".to_string(),
        }
    }

    /// The identity a key spells: the inverse of [`Identity::key`] for a named one.
    pub fn from_key(key: &str) -> Option<Identity> {
        let named = |rest: &str| (!rest.is_empty()).then(|| rest.to_string());
        key.strip_prefix("agent:").and_then(named).map(Identity::Agent).or_else(|| key.strip_prefix("mind:").and_then(named).map(Identity::Mind))
    }

    /// The key, when this caller can be told from every other: not the companion, whose turns
    /// share one identity.
    pub fn named_key(&self) -> Option<String> {
        (!matches!(self, Identity::Companion)).then(|| self.key())
    }
}

/// [`mind_id_now`] before it is spelled.
pub fn identity_now() -> Option<Identity> {
    proved_now().map(|(who, _)| who)
}

/// [`identity_now`], and the reader's memory key when the shell proved it: an agent whose token
/// it believed, the companion, or a Mind matched by the pid of its process. A Mind matched only
/// by the name of its program (or its scope) is a guess at which Mind: no key, so no memory.
/// A proved Mind's key is its attach key and pid, never its name, which any attach may choose.
pub fn proved_now() -> Option<(Identity, Option<String>)> {
    let caller = yantrik_app_runtime::control::caller();
    let pid = caller.as_ref().and_then(|c| u32::try_from(c.pid).ok()).filter(|p| *p > 0);
    proof_of(
        crate::control_agent_terminal::calling_agent().map(|a| a.map(|id| id.0)),
        pid,
        std::process::id(),
        || crate::caller_identity::resolve(pid.unwrap_or_default() as i32),
        || crate::mind_view_launched::named_by_scope(pid.unwrap_or_default()),
    )
}

/// The rule behind [`proved_now`], with what it reads handed in. `agent` is the token's answer
/// if one was presented; `pid` is the kernel's pid for the caller.
pub fn proof_of(
    agent: Option<Result<String, String>>,
    pid: Option<u32>,
    own_pid: u32,
    resolve: impl FnOnce() -> crate::caller_identity::CallerIdentity,
    scope: impl FnOnce() -> Option<Identity>,
) -> Option<(Identity, Option<String>)> {
    if let Some(agent) = agent {
        return agent.ok().map(|id| (Identity::Agent(id.clone()), Some(Identity::Agent(id).key())));
    }
    let pid = pid?;
    if pid == own_pid {
        return Some((Identity::Companion, Some(Identity::Companion.key())));
    }
    let who = resolve();
    match who.attached_mind {
        Some(name) => {
            let key = who.pid_mind.and_then(|m| Some(format!("mind:{}:{}", m.id, m.pid?)));
            Some((Identity::Mind(name), key))
        }
        None => scope().map(|i| (i, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caller_identity::{identify, Mind};
    use yantrik_ipc_transport::peer_identity::ProcessFacts;

    fn facts(pid: i32, exe: &str, cmdline: &str) -> ProcessFacts {
        ProcessFacts { pid, exe: exe.to_string(), short_cmdline: cmdline.to_string(), started: pid as u64 * 100 }
    }

    fn hermes_chain(attach_pid: i32) -> Vec<ProcessFacts> {
        vec![
            facts(7311, "/usr/bin/python3.11", "python3 yos act x"),
            facts(attach_pid, "/home/u/hermes-agent/venv/bin/python", "python -m hermes_cli.main gateway run"),
        ]
    }

    fn hermes(id: &str, pid: Option<u32>) -> Mind {
        Mind { id: id.into(), name: "Hermes Agent".into(), pid }
    }

    fn proof(agent: Option<Result<String, String>>, pid: Option<u32>, minds: &[Mind]) -> Option<(Identity, Option<String>)> {
        proof_of(agent, pid, 100, || identify(hermes_chain(minds.iter().find_map(|m| m.pid).map_or(696, |p| p as i32)), minds), || Some(Identity::Mind("Scoped".into())))
    }

    #[test]
    fn a_name_only_match_is_not_proved() {
        let got = proof(None, Some(7311), &[hermes("hermes", None)]).expect("named");
        assert_eq!(got.0, Identity::Mind("Hermes Agent".into()));
        assert_eq!(got.1, None, "the program's name is a guess");
    }

    #[test]
    fn a_pid_match_is_proved_and_keyed_by_attach_key_and_pid() {
        let got = proof(None, Some(7311), &[hermes("hermes.2", Some(696))]).expect("named");
        assert_eq!(got.0, Identity::Mind("Hermes Agent".into()));
        assert_eq!(got.1.as_deref(), Some("mind:hermes.2:696"));
    }

    #[test]
    fn two_attaches_under_one_name_have_two_memories() {
        let key = |id, pid| proof(None, Some(7311), &[hermes(id, Some(pid))]).and_then(|p| p.1);
        assert_ne!(key("hermes", 696), key("hermes.2", 696), "another attach key");
        assert_ne!(key("hermes", 696), key("hermes", 697), "another process");
        assert!(key("hermes", 696).is_some_and(|k| !k.contains("Hermes")), "the announced name is not in the key");
    }

    #[test]
    fn a_token_is_believed_or_nothing() {
        let believed = proof(Some(Ok("a1".into())), Some(7311), &[]).expect("agent");
        assert_eq!((believed.0, believed.1.as_deref()), (Identity::Agent("a1".into()), Some("agent:a1")));
        let refused = proof(Some(Err("no".into())), Some(7311), &[hermes("hermes", Some(696))]);
        assert_eq!(refused, None, "a bad token does not fall through to the pid match");
    }

    #[test]
    fn our_own_pid_is_the_companion_and_a_scope_is_not_proved() {
        assert_eq!(proof(None, Some(100), &[]), Some((Identity::Companion, Some("companion".into()))));
        let scoped = proof(None, Some(7311), &[]).expect("scope");
        assert_eq!(scoped, (Identity::Mind("Scoped".into()), None));
        assert_eq!(proof(None, None, &[]), None, "no pid, no caller");
    }
}
