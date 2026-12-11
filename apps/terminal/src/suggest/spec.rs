//! A tool's subcommands and flags, as data (#1661).
//!
//! One JSON file a tool, in this shape (every `about` is one line):
//!
//! ```json
//! { "command": "git",
//!   "subcommands": [ { "name": "checkout", "about": "Switch branches or restore files",
//!                      "flags": [ { "name": "-b", "about": "Create and switch to a new branch" } ] } ],
//!   "flags": [ { "name": "--version", "about": "Print the version" } ] }
//! ```
//!
//! `flags` at the top are the tool's own, offered before any subcommand; a subcommand's `flags` are
//! offered after it. The specs the app ships are in `apps/terminal/suggest/` and compiled in. To add
//! one with no code, put a file of the same shape in the `suggest/` folder of the app's data
//! folder: a file there replaces the shipped spec of the same `command`. A file that is not this
//! shape is skipped.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::{Kind, Row};

#[derive(Debug, Clone, Deserialize)]
pub struct Flag {
    pub name: String,
    #[serde(default)]
    pub about: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Subcommand {
    pub name: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub flags: Vec<Flag>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Spec {
    pub command: String,
    #[serde(default)]
    pub subcommands: Vec<Subcommand>,
    #[serde(default)]
    pub flags: Vec<Flag>,
}

/// The shipped specs: the nine tools the Terminal knows.
const SHIPPED: [&str; 9] = [
    include_str!("../../suggest/git.json"),
    include_str!("../../suggest/cargo.json"),
    include_str!("../../suggest/apt.json"),
    include_str!("../../suggest/systemctl.json"),
    include_str!("../../suggest/ssh.json"),
    include_str!("../../suggest/docker.json"),
    include_str!("../../suggest/npm.json"),
    include_str!("../../suggest/python.json"),
    include_str!("../../suggest/yos.json"),
];

#[derive(Debug, Clone, Default)]
pub struct Specs {
    by_command: HashMap<String, Spec>,
}

impl Specs {
    /// The shipped specs, and then those a person added in `extra` (a folder of `*.json`).
    pub fn load(extra: Option<&Path>) -> Specs {
        let mut specs = Specs::default();
        for text in SHIPPED {
            if let Ok(spec) = serde_json::from_str::<Spec>(text) {
                specs.by_command.insert(spec.command.clone(), spec);
            }
        }
        let files = extra.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().filter_map(Result::ok);
        for file in files.filter(|f| f.path().extension().is_some_and(|e| e == "json")) {
            match std::fs::read_to_string(file.path()).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Spec>(&t).map_err(|e| e.to_string())) {
                Ok(spec) if !spec.command.trim().is_empty() => {
                    specs.by_command.insert(spec.command.clone(), spec);
                }
                Ok(_) => tracing::warn!(file = %file.path().display(), "a suggestion spec names no command"),
                Err(e) => tracing::warn!(file = %file.path().display(), "a suggestion spec was skipped: {e}"),
            }
        }
        specs
    }

    pub fn commands(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.by_command.keys().map(String::as_str).collect();
        all.sort_unstable();
        all
    }

    fn spec_for(&self, command: &str) -> Option<&Spec> {
        // `python3`, `python3.12` and `/usr/bin/git` are the tool they name.
        let name = command.rsplit('/').next().unwrap_or(command);
        self.by_command.get(name).or_else(|| {
            let bare = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
            (bare != name).then(|| self.by_command.get(bare)).flatten()
        })
    }

    /// The subcommand a line has named so far: the first word after the command that is not a flag.
    fn chosen<'a>(&'a self, spec: &'a Spec, args: &[&str]) -> Option<&'a Subcommand> {
        args.iter().find(|a| !a.starts_with('-')).and_then(|a| spec.subcommands.iter().find(|s| s.name == *a))
    }

    /// Whether the cursor's word is where this tool names a subcommand.
    pub fn knows_subcommands(&self, words: &[&str], word: &str) -> bool {
        let Some(spec) = words.first().and_then(|c| self.spec_for(c)) else { return false };
        !word.starts_with('-') && !spec.subcommands.is_empty() && self.chosen(spec, &words[1..]).is_none()
    }

    /// Rows for the cursor's `word` after `words` (the line before it): subcommands where one is
    /// named, flags for a word that starts with `-`. Each row is the whole line, `before` kept.
    pub fn rows(&self, words: &[&str], word: &str, before: &str) -> Vec<Row> {
        let Some(spec) = words.first().and_then(|c| self.spec_for(c)) else { return Vec::new() };
        let args = &words[1..];
        let row = |name: &str, about: &str, kind| Row { label: name.into(), line: format!("{before}{name}"), kind, note: about.into() };
        let chosen = self.chosen(spec, args);
        if word.starts_with('-') {
            let own = chosen.map(|s| s.flags.as_slice()).unwrap_or_default();
            return own
                .iter()
                .chain(&spec.flags)
                .filter(|f| f.name.starts_with(word) && f.name != word && !args.contains(&f.name.as_str()))
                .map(|f| row(&f.name, &f.about, Kind::Flag))
                .collect();
        }
        if chosen.is_some() {
            return Vec::new();
        }
        spec.subcommands.iter().filter(|s| s.name.starts_with(word) && s.name != word).map(|s| row(&s.name, &s.about, Kind::Subcommand)).collect()
    }
}
