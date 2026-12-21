//! "Give it the desktop's tools": attach a CLI coding agent the person runs (#1791).
//!
//! Codex, Claude Code and Gemini keep their own models and their own sign-ins. They are never
//! wired silently (many-minds design, PR #720): the person presses **Give <agent> the desktop's
//! tools**, and that press does three things, all here and all testable without a window:
//!
//! 1. [`config`] registers the `yos` and `yantrikdb` MCP servers in the agent's own config file.
//!    Only the MCP section is read or written. The agent's credentials (`auth.json`,
//!    `.credentials.json`, `oauth_creds.json`) are never opened, and no function here returns,
//!    logs or puts into an error any content of a config file.
//! 2. [`registry`] mints an identity: a random token, kept as a 0600 file in the agent's config
//!    dir (where its `yos-mcp` reads it) and, as a SHA-256 only, in the shell's own record.
//! 3. The shell then believes that token as `AttachedMind{name}` ([`registry::Registry::resolve`]).
//!
//! **Take back** ([`attach::take_back`]) removes exactly what was added, deletes the token file
//! and drops the digest, so the very next act of a running agent is refused.
//!
//! The `show_to_person` decision for such an agent is `yantrik_shell_core::show_app` (`Caller::AttachedCli`, `ask_first`).

pub mod agent;
pub mod attach;
pub mod config;
pub mod press;
pub mod registry;

pub use agent::Agent;
pub use attach::{attach, take_back, Outcome, Spec};
pub use press::PressGate;
pub use registry::{Registry, TOKEN_FILE};
