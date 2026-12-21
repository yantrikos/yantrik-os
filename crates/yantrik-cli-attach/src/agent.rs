//! The three agents, and where each keeps its MCP section and the identity file.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    Claude,
    Codex,
    Gemini,
}

pub const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Gemini];

impl Agent {
    /// The name receipts, "What left this machine", the Witness and Mind View carry.
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Gemini => "Gemini",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Gemini => "gemini",
        }
    }

    pub fn from_id(id: &str) -> Option<Agent> {
        ALL.into_iter().find(|a| a.id() == id)
    }

    /// The agent's own directory under `home` (`~/.codex`, `~/.claude`, `~/.gemini`).
    pub fn dir(self, home: &Path) -> PathBuf {
        home.join(match self {
            Agent::Claude => ".claude",
            Agent::Codex => ".codex",
            Agent::Gemini => ".gemini",
        })
    }

    /// The file whose MCP section is written. Claude Code's is beside its directory, not in it.
    pub fn config_file(self, home: &Path) -> PathBuf {
        match self {
            Agent::Claude => home.join(".claude.json"),
            Agent::Codex => self.dir(home).join("config.toml"),
            Agent::Gemini => self.dir(home).join("settings.json"),
        }
    }

    pub fn is_toml(self) -> bool {
        self == Agent::Codex
    }
}
