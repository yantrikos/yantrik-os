//! Pure tool implementations for the Yantrik companion agent.
//!
//! These tools depend only on companion-core (Tool trait, ToolContext, helpers)
//! and have no dependency on the full companion crate. This enables faster
//! incremental builds — changing a tool file only recompiles this crate (~15K LOC)
//! instead of the entire companion (~81K LOC).

// Re-export core types at crate root so `use super::{Tool, ...}` works in tool files.
pub use yantrik_companion_core::tools::*;
pub use yantrik_companion_core::permission::{PermissionLevel, parse_permission};
pub use yantrik_companion_core::sanitize;

pub mod antivirus;
pub mod app_reach;
pub mod app_start;
pub mod app_await;
pub mod app_ask;
pub mod app_act;
pub mod app_guard;
pub mod app_reviewed;
pub mod app_ui;
pub mod asks;
pub mod asks_files;
pub mod asks_memory;
#[cfg(all(unix, any(test, feature = "test-support")))]
pub mod fake_shell;
#[cfg(all(unix, any(test, feature = "test-support")))]
pub mod asks_scenarios;
#[cfg(all(test, unix))]
mod asks_tests;
#[cfg(all(test, unix))]
mod asks_files_tests;
pub mod archive;
pub mod artifacts;
pub mod bluetooth;
pub mod browser;
pub mod browser_lifecycle;
pub mod browser_side;
mod browser_spawn;
pub mod calculator;
pub mod canvas;
pub mod claude;
pub mod clipboard;
pub mod coder;
mod coder_sandbox;
mod coder_deps;
mod coder_dirfd;
mod coder_files;
mod coder_script_view;
mod coder_promote;
#[cfg(all(test, unix))]
mod coder_round9_tests;
#[cfg(test)]
mod coder_round10_tests;
#[cfg(all(test, unix))]
mod coder_round11_tests;
#[cfg(all(test, unix))]
mod coder_round12_tests;
pub mod desktop;
pub mod discovery;
pub mod disk;
mod disk_scan;
pub mod display;
pub mod docker;
pub mod edit;
pub mod encoding;
pub mod files;
pub mod firewall;
pub mod foreign_ui;
pub mod git;
pub mod git_clone;
pub mod git_guard;
pub mod git_quote;
pub mod git_run;
pub mod git_secrets;
pub mod github;
pub mod glob;
pub mod grep;
pub mod home_assistant;
pub mod knowledge;
pub mod media;
pub mod memory_hygiene;
pub mod network;
pub mod networking;
pub mod outward;
pub mod package;
pub mod pipe;
/// What run_command may run, without a shell (#445).
pub mod safe_command;
mod screen_read;
/// What a `run_command` listing shows: protected entries filtered from its output (#1247).
pub mod safe_command_listing;
pub mod plugin;
pub mod process;
pub mod provider_keys;
pub mod project;
pub mod service;
pub mod golden;
pub mod spawn;
pub mod ssh;
pub mod system;
pub mod terminal;
pub mod terminal_analysis;
pub mod text;
pub mod time;
pub mod vault_key;
pub mod vault;
pub mod vision;
pub mod wallpaper;
pub mod research_offer;
pub mod weather;
pub mod wifi;
pub mod window;
pub mod workspace;

use yantrik_companion_core::tools::ToolRegistry;

/// Write a file the tools hand back to the model (a diagram, a screenshot) into our private
/// scratch dir (`yantrik_ml::private_dir`), and return its path. Not `/tmp`, where a fixed name
/// is one any other account can pre-plant; and never through a link or second name left at
/// `name`, since the file tools can write into scratch too. Request bodies and captures that no
/// one needs afterwards go through pipes instead (`pipe.rs`).
pub(crate) fn write_scratch(name: &str, contents: &[u8]) -> Result<String, String> {
    yantrik_ml::private_dir::write_scratch(name, contents).map_err(|e| format!("Failed to write {name}: {e}"))
}

/// Register all pure tools into the given registry: the built-in ones, then those the person's
/// plugin files define (`plugin.rs`, which start through `spawn::mind_command`).
pub fn register_all(reg: &mut ToolRegistry) {
    register_builtin(reg);
    plugin::load_plugins(reg);
}

/// The tools this crate defines itself, which `tools.golden` lists one by one (golden_tests.rs).
pub(crate) fn register_builtin(reg: &mut ToolRegistry) {
    antivirus::register(reg);
    app_ui::register(reg);
    archive::register(reg);
    artifacts::register(reg);
    bluetooth::register(reg);
    browser::register(reg);
    browser_lifecycle::register(reg);
    calculator::register(reg);
    // canvas and vision require config params — registered by companion
    claude::register(reg);
    clipboard::register(reg);
    coder::register(reg);
    desktop::register(reg);
    discovery::register(reg);
    disk::register(reg);
    display::register(reg);
    docker::register(reg);
    edit::register(reg);
    encoding::register(reg);
    files::register(reg);
    firewall::register(reg);
    foreign_ui::register(reg);
    git::register(reg);
    // github requires config param — registered by companion
    glob::register(reg);
    grep::register(reg);
    // home_assistant requires config params — registered by companion
    knowledge::register(reg);
    media::register(reg);
    memory_hygiene::register(reg);
    // network requires config params — registered by companion
    networking::register(reg);
    package::register(reg);
    process::register(reg);
    project::register(reg);
    service::register(reg);
    ssh::register(reg);
    system::register(reg);
    terminal::register(reg);
    terminal_analysis::register(reg);
    text::register(reg);
    time::register(reg);
    vault::register(reg);
    wallpaper::register(reg);
    weather::register(reg);
    wifi::register(reg);
    window::register(reg);
    workspace::register(reg);
}

#[cfg(test)]
mod capture_rule_tests;
#[cfg(all(test, unix))]
mod safe_command_secret_tests;
#[cfg(all(test, unix))]
mod gate12_tests;
#[cfg(test)]
mod golden_tests;
