//! Ordinary-looking names an agent does not write, because something else acts on them later (#1877).
//!
//! The hidden-place rule (writes.rs) keeps an agent out of dot folders. Three things that act on
//! their own have no dot in the name:
//!
//! - **`node_modules`**: node looks for a missing module in the `node_modules` of every parent
//!   folder, so `~/node_modules/<name>` is loaded by the harnesses the desktop itself starts from
//!   ~/.local/lib;
//! - **a git directory by its shape**: git takes any folder holding `HEAD`, `objects` and `refs` for
//!   a repository, and its `config` names programs git runs. Without `HEAD` there is no such folder,
//!   and nothing is made or saved in one that is already there;
//! - **files other agents read as the person's orders**: `AGENTS.md`, `CLAUDE.md` and their like.
//!
//! Decided, not overlooked: `Makefile`, `package.json`, `conftest.py`, `build.rs` and `justfile` stay
//! allowed; the person has to run something first. Reading is unchanged. The person is not asked this.

use std::path::{Component, Path};

use super::resolve;

/// Files an agent started in the folder takes as its instructions, lowercased.
const ORDERS: &[&str] = &[
    "agent.md", "agents.md", "agents.local.md", "agents.override.md", "claude.md", "claude.local.md", "codex.md",
    "copilot-instructions.md", "crush.md", "cursorrules", "gemini.md", "hermes.md", "qwen.md", "skill.md", "soul.md",
    "warp.md", "windsurfrules",
];

/// Whether a file of this name is read by agents as the person's instructions, in any case.
pub fn read_as_orders(name: &str) -> bool {
    let name = name.to_lowercase();
    ORDERS.contains(&name.as_str()) || name.ends_with(".mdc")
}

/// Refuse an agent making or saving `path` in `home` when something else would act on it: checked as
/// written and where it resolves, so a link does not make it an ordinary path. `Err` ends with the
/// reason alone, as every refusal of this rule does.
pub fn left_for_others(path: &Path, home: &Path) -> Result<(), String> {
    judge(path, home)?;
    match (resolve(path), home.canonicalize()) {
        (Some(real), Ok(home)) => judge(&real, &home),
        _ => Ok(()),
    }
}

fn judge(path: &Path, home: &Path) -> Result<(), String> {
    let Ok(rest) = path.strip_prefix(home) else { return Ok(()) };
    let shown = path.display();
    let named = |c: Component| match c {
        Component::Normal(part) => part.to_string_lossy().to_lowercase(),
        _ => String::new(),
    };
    if rest.components().any(|c| named(c) == "node_modules") {
        return Err(format!("an agent does not write into node_modules, whose code other programs load by themselves; {shown} is loaded_by_programs"));
    }
    let last = rest.components().next_back().map(named).unwrap_or_default();
    if read_as_orders(&last) {
        return Err(format!("other agents read a file of that name as the person's instructions, so an agent does not write one; the person can, or can allow a command; {shown} is instructions"));
    }
    let git = "git takes such a folder for a repository, and a repository's settings can run programs";
    if matches!(last.as_str(), "head" | "commondir" | "gitdir") {
        return Err(format!("{git}; {shown} is git_directory"));
    }
    // Something in, or anywhere below, a folder that is one already, or would be with one more name.
    let inside_one = path.ancestors().skip(1).take_while(|dir| dir.starts_with(home)).any(|dir| {
        dir.join("HEAD").is_file() && (dir.join("objects").is_dir() || dir.join("refs").is_dir())
    });
    if inside_one {
        return Err(format!("{git}; {shown} is git_directory"));
    }
    Ok(())
}
