//! Who a call is from, as a typed value: an agent, or a program. Rendered to a string only at
//! the edge (a store's `creator` field, a receipt line).
//!
//! Two kinds of caller end up in one string field. They are told apart by how the string is
//! spelled, so the spelling is made here and nowhere else: [`Identity::Agent`] is the only
//! thing that renders as `agent <id>`, and [`Identity::Program`] can never render that way — a
//! program's name is whatever its file or command line says, which the process controls, so a
//! name that would read as the agent form is rendered with a `program ` in front of it.
//!
//! Reading is the same rule from the other side: [`Identity::parse`] gives back an agent only
//! for the exact agent spelling (`agent <mind>:<conversation>`). Anything else — including a
//! stored string that merely looks close — is a program.

/// An agent's identity, or a program's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// An agent id as the shell's reach file knows it: `<mind>:<conversation>`.
    Agent(String),
    /// What the kernel's account of the calling process led to. Never an agent.
    Program(String),
}

const AGENT_WORD: &str = "agent";

fn is_plain_agent_id(id: &str) -> bool {
    !id.is_empty() && id.contains(':') && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl Identity {
    /// The agent a reach (or fake) knows.
    pub fn agent(id: impl Into<String>) -> Identity {
        Identity::Agent(id.into())
    }

    /// A program by name. Nothing is checked here; [`render`](Identity::render) keeps it out of
    /// the agent form.
    pub fn program(name: impl Into<String>) -> Identity {
        Identity::Program(name.into())
    }

    pub fn is_agent(&self) -> bool {
        matches!(self, Identity::Agent(_))
    }

    /// The string a store keeps and a person reads. Empty only for an empty program name.
    pub fn render(&self) -> String {
        match self {
            Identity::Agent(id) => format!("{AGENT_WORD} {id}"),
            Identity::Program(name) => safe_program_name(name),
        }
    }

    /// Reads a stored or received string. An agent only for the exact agent spelling.
    pub fn parse(text: &str) -> Identity {
        match text.strip_prefix("agent ") {
            Some(id) if is_plain_agent_id(id) => Identity::Agent(id.to_string()),
            _ => Identity::Program(text.to_string()),
        }
    }
}

/// Whether a stored identity string reads as an agent.
pub fn is_agent_identity(text: &str) -> bool {
    Identity::parse(text).is_agent()
}

/// A program's name, kept out of the agent form: control characters become spaces, and a name
/// whose first word is `agent` (any case, any leading blank) is prefixed with `program `.
pub fn safe_program_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let lead = clean.trim_start();
    let first = lead.split_whitespace().next().unwrap_or("");
    let looks_like_agent = first.eq_ignore_ascii_case(AGENT_WORD)
        || (lead.len() >= AGENT_WORD.len()
            && lead[..AGENT_WORD.len()].eq_ignore_ascii_case(AGENT_WORD)
            && lead[AGENT_WORD.len()..].starts_with(|c: char| c.is_whitespace()));
    if looks_like_agent {
        format!("program {}", clean.trim())
    } else {
        clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_renders_and_reads_back_as_an_agent() {
        let a = Identity::agent("mind:7");
        assert_eq!(a.render(), "agent mind:7");
        assert_eq!(Identity::parse(&a.render()), a);
    }

    #[test]
    fn an_ordinary_program_name_is_unchanged() {
        for n in ["hermes_cli.main", "forge.py", "curl", "agentd", "my agent.sh", "agent-runner"] {
            assert_eq!(Identity::program(n).render(), n);
            assert!(!Identity::parse(n).is_agent());
        }
    }

    #[test]
    fn a_program_name_that_imitates_the_agent_form_never_renders_as_it() {
        for n in ["agent mind:7", "Agent mind:7", "  agent mind:7", "agent\u{a0}mind:7", "agent\tmind:7", "agent", "\nagent mind:7"] {
            let shown = Identity::program(n).render();
            assert!(!shown.to_lowercase().trim_start().starts_with("agent"), "{n:?} -> {shown:?}");
            assert!(!is_agent_identity(&shown), "{n:?} -> {shown:?}");
        }
    }

    #[test]
    fn a_stored_string_that_only_looks_like_an_agent_is_a_program() {
        for s in ["agent ", "agent x", "agent mind:7 extra", "Agent mind:7", " agent mind:7", "agent\nmind:7", "agentmind:7"] {
            assert!(!is_agent_identity(s), "{s:?}");
        }
        assert!(is_agent_identity("agent pi:c-7f3a91"));
    }
}
