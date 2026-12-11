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
//!
//! # Stored data
//!
//! A creator stored before #1636 that exactly matches the agent spelling cannot be told from a
//! real agent after the fact. The form is closed going forward: a program's name can no longer
//! produce it.
//!
//! # Limits
//!
//! Programs are told apart by name, so two programs with one name are one identity. Callers that
//! print a stored identity should show its kind ([`Identity::from_stored`]), not its text alone.

/// An agent's identity, or a program's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    /// An agent id as the shell's reach file knows it: `<mind>:<conversation>`.
    Agent(String),
    /// What the kernel's account of the calling process led to. Never an agent.
    Program(String),
}

const AGENT_WORD: &str = "agent";

/// The agent grammar the host produces: `<mind>[.<n>]:<conversation>` with the mind in
/// `[a-z0-9_-]+(\.[0-9]+)?` and the conversation in `[a-z0-9-]+` (`main`, `gateway`, `c-<hex>`,
/// a number). Anything else is not an agent, however it is spelled.
fn is_plain_agent_id(id: &str) -> bool {
    let Some((mind, conversation)) = id.split_once(':') else { return false };
    let (name, number) = match mind.split_once('.') {
        Some((name, n)) => (name, Some(n)),
        None => (mind, None),
    };
    let word = |t: &str, extra: &[u8]| !t.is_empty() && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b));
    word(name, b"_-") && number.is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) && word(conversation, b"-")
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

    /// The string a store keeps and a person reads. An agent id that [`parse`](Identity::parse)
    /// would not accept (no `:`, or whitespace or control characters in it) is never rendered
    /// as an agent: it comes out in the program form, so render and parse cannot drift apart.
    pub fn render(&self) -> String {
        match self {
            Identity::Agent(id) if is_plain_agent_id(id) => format!("{AGENT_WORD} {id}"),
            Identity::Agent(id) => safe_program_name(&format!("{AGENT_WORD} {id}")),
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

    /// A stored creator, for showing to a person: what kind it is, and its name cleaned of
    /// anything a person cannot see. A program whose name imitates the agent form is a program.
    pub fn from_stored(text: &str) -> Identity {
        match Identity::parse(text) {
            Identity::Program(name) => Identity::Program(safe_program_name(&name)),
            agent => agent,
        }
    }
}

/// Whether a stored identity string reads as an agent.
pub fn is_agent_identity(text: &str) -> bool {
    Identity::parse(text).is_agent()
}

/// Characters a person cannot see, or that change how neighbouring text reads: format (Cf) and
/// default-ignorable characters. (The bidirectional controls are not here: `one_line` turns them into spaces, as it always has.)
fn is_invisible(c: char) -> bool {
    !crate::plain_text::is_bidi_control(c)
        && matches!(c,
            '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{180B}'..='\u{180F}'
            | '\u{200B}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
            | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
            | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// The one cleaner for a name a process wrote about itself, for the executable-name path and
/// the command-line path alike: invisible characters dropped, control characters and runs of
/// blanks made one space, ends trimmed.
pub fn clean_name(name: &str) -> String {
    let visible: String = name.chars().filter(|c| !is_invisible(*c)).collect();
    crate::plain_text::one_line(&visible)
}

/// A program's name, kept out of the agent form: cleaned by [`clean_name`], and a name whose
/// first word is `agent` (any case) is prefixed with `program `.
pub fn safe_program_name(name: &str) -> String {
    let clean = clean_name(name);
    // Joiners and variation selectors stay in a name (they are part of ordinary text), but they do
    // not hide the word `agent`: the first word is judged without them.
    let first: String = clean
        .split_whitespace()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !matches!(c, '\u{200C}' | '\u{200D}' | '\u{FE00}'..='\u{FE0F}'))
        .collect();
    if first.eq_ignore_ascii_case(AGENT_WORD) {
        format!("program {clean}")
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

    #[test]
    fn non_ascii_names_never_panic_and_ordinary_ones_are_unchanged() {
        for n in ["Привет.sh", "脚本脚本.py", "😀😀😀.sh", "ааааа", "", "   ", "\u{200b}", "агент mind:7", "देवनागरी.py"] {
            let _ = safe_program_name(n);
        }
        for n in ["Привет.sh", "脚本脚本.py", "देवनागरी.py"] {
            assert_eq!(safe_program_name(n), n);
        }
        assert_eq!(safe_program_name(""), "");
        assert_eq!(safe_program_name("  \t "), "");
    }

    #[test]
    fn invisible_characters_do_not_hide_the_agent_form() {
        for n in ["\u{200b}agent mind:7", "agent\u{200b} mind:7", "\u{202e}agent mind:7", "ag\u{2060}ent mind:7", "\u{feff}Agent mind:7"] {
            let shown = Identity::program(n).render();
            assert!(shown.starts_with("program "), "{n:?} -> {shown:?}");
            assert!(!is_agent_identity(&shown));
        }
        assert_eq!(safe_program_name("evil\u{202e}gnp.exe"), "evil gnp.exe");
    }

    /// A few hundred arbitrary strings from a fixed seed: never a panic, never an agent.
    #[test]
    fn arbitrary_names_never_panic_and_never_read_as_an_agent() {
        let pool: Vec<&str> = vec![
            "agent", "Agent", "AGENT", " ", "\t", "\n", "\u{a0}", "\u{200b}", "\u{202e}", ":", "mind:7", "я", "脚", "😀", "é", "x", "/", "\0", "-", ".py",
        ];
        let mut state: u64 = 0x5DEECE66D;
        for _ in 0..600 {
            let mut name = String::new();
            for _ in 0..(1 + state % 7) {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                name.push_str(pool[((state >> 33) as usize) % pool.len()]);
            }
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let shown = safe_program_name(&name);
            assert!(!is_agent_identity(&shown), "{name:?} -> {shown:?}");
            assert!(!is_agent_identity(&Identity::program(name.clone()).render()), "{name:?}");
        }
    }

    #[test]
    fn render_and_parse_agree_for_every_reach_id_form() {
        for id in ["mind:7", "pi:c-7f3a91", "deepseek:c-1a2b3c", "pi:main", "hermes:c1"] {
            assert_eq!(Identity::parse(&Identity::agent(id).render()), Identity::agent(id));
        }
        // An id `parse` would not accept is never rendered as an agent: it comes out as a program.
        for id in ["nocolon", "has space:1", "a:b\nc", ""] {
            let shown = Identity::agent(id).render();
            assert!(!is_agent_identity(&shown), "{id:?} -> {shown:?}");
        }
    }

    #[test]
    fn a_stored_creator_is_shown_as_its_kind() {
        assert_eq!(Identity::from_stored("agent pi:main"), Identity::agent("pi:main"));
        assert_eq!(Identity::from_stored("forge.py"), Identity::program("forge.py"));
        for imitation in ["agent mind:7 ", "Agent mind:7", "\u{200b}agent mind:7", "agent\u{a0}mind:7", "agent mind"] {
            assert!(!Identity::from_stored(imitation).is_agent(), "{imitation:?}");
        }
        assert_eq!(Identity::from_stored("evil\u{202e}gnp.exe"), Identity::program("evil gnp.exe"));
    }

    #[test]
    fn joiners_and_variation_selectors_stay_in_ordinary_names() {
        for n in ["می\u{200c}خواهم.py", "क्\u{200d}ष.py", "\u{2764}\u{fe0f}.sh"] {
            assert_eq!(safe_program_name(n), n);
        }
        // Not agents; each renders as a program (the joiner stays in the text, the word is judged without it).
        for n in ["agent\u{200d} x:y", "ag\u{200c}ent x:y"] {
            let shown = Identity::program(n).render();
            assert!(shown.starts_with("program "), "{n:?} -> {shown:?}");
            assert!(!is_agent_identity(&shown));
        }
    }

    #[test]
    fn only_the_hosts_agent_grammar_is_an_agent() {
        for id in ["mind:7", "pi:main", "pi:gateway", "pi:c-7f3a91", "hermes:c1", "deepseek:c-1a2b3c", "my_mind-2.3:c-0f"] {
            assert_eq!(Identity::parse(&Identity::agent(id).render()), Identity::agent(id), "{id}");
        }
        for id in ["pi:c\u{200b}1", "pi:\u{202e}c1", "p\u{0456}:main", "PI:main", "pi:", ":main", "pi.:main", "pi.x:main", "pi:a:b", "pi:c_1"] {
            let shown = Identity::agent(id).render();
            assert!(!is_agent_identity(&shown), "{id:?} -> {shown:?}");
            assert!(!is_agent_identity(&format!("agent {id}")), "{id:?} read from a stored creator");
        }
    }

    #[test]
    fn from_stored_cleans_a_programs_name_like_render_does() {
        assert_eq!(Identity::from_stored("Agent mind:7"), Identity::program("program Agent mind:7"));
        assert_eq!(Identity::from_stored("agent mind:7 "), Identity::program("program agent mind:7"));
    }
}
