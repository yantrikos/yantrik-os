//! What Notes remembers between runs: the note each window last had open, so Notes opens on it.

use std::collections::BTreeMap;

use yantrik_app::app::WindowId;
use yantrik_app::settings::Settings;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    /// A window's number, and the file name of the note it last had open.
    #[serde(default)]
    pub last: BTreeMap<String, String>,
}

impl Settings for Kept {
    const SCHEMA: u32 = 1;
}

impl Kept {
    pub fn last_in(&self, window: WindowId) -> Option<&str> {
        self.last.get(&window.0.to_string()).map(String::as_str)
    }

    /// Sets the note `window` last had open; whether that changed anything.
    pub fn set(&mut self, window: WindowId, id: &str) -> bool {
        let key = window.0.to_string();
        if self.last.get(&key).is_some_and(|v| v == id) {
            return false;
        }
        self.last.insert(key, id.to_string());
        true
    }
}
