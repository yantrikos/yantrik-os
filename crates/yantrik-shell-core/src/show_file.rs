//! A made or named file, shown on the person's own screen (#2153, part of #2150).

use crate::agent_open::Handler;
use crate::apps::DesktopEntry;
use crate::show_app::Situation;

/// What the file system says of the file, read by the caller.
#[derive(Debug, Clone, Copy)]
pub struct FileFacts {
    pub regular: bool,
    pub executable: bool,
}

/// What to show, and what to tell the person about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub receipt: String,
    pub answer: String,
}

/// Whether a file may be shown now, by the app the person's own rule picked.
pub fn decide(file: &str, facts: FileFacts, handler: Handler, s: &Situation) -> Result<Opened, String> {
    let _ = (file, facts, handler, s);
    Err("not yet".into())
}

/// The name of an app as the answer says it.
pub fn app_words(handler: Handler, installed: &[DesktopEntry]) -> String {
    let _ = (handler, installed);
    String::new()
}

#[cfg(test)]
#[path = "show_file_tests.rs"]
mod tests;
