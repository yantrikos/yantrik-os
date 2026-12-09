//! What the person picked, kept across restarts: the one model every mind on Yantrik models
//! answers with, the effort each mind thinks at, and the models picked most recently (the model
//! menu lists them first).
//!
//! The pick is one for every mind (design/onboarding-one-model-one-memory-2026-10-10.md): a
//! harness's config says `"model": "picked"`, the gateway resolves it here at each call, and so
//! changing it in the picker changes it for every mind at once, with no config rewritten.
//! `~/.config/yantrik/picker.json`. No key in it: a model is `<account>/<model>`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How many recent models the menu lists first.
pub const RECENT: usize = 5;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MindChoice {
    /// `<account>/<model>`, or "" for the mind's own.
    pub model: String,
    /// `easy` … `xhigh`, or "".
    pub effort: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choices {
    /// The one model picked, `<account>/<model>`, or "" for none yet.
    pub model: String,
    /// By harness id. A mind's own `model` here (`set_harness_llm`) is kept when the model is next
    /// picked for every mind: that pick moves only the minds that were never given their own.
    pub minds: BTreeMap<String, MindChoice>,
    /// Newest first.
    pub recent: Vec<String>,
}

impl Choices {
    pub fn of(&self, mind: &str) -> MindChoice {
        let mut c = self.minds.get(mind).cloned().unwrap_or_default();
        if c.model.is_empty() {
            c.model = self.model.clone();
        }
        c
    }

    /// Every mind without a model of its own answers with `model` from now on. Picked while `mind`
    /// was showing, that mind's own model is replaced too (the person's pick wins over an agent's
    /// earlier one); "" is for every mind at once, and leaves every mind's own model alone. It goes
    /// to the front of the recent list.
    pub fn pick_model(&mut self, mind: &str, model: &str) {
        if let Some(c) = self.minds.get_mut(mind) {
            c.model.clear();
        }
        self.model = model.to_string();
        self.recent.retain(|m| m != model);
        self.recent.insert(0, model.to_string());
        self.recent.truncate(RECENT * 2);
    }

    /// `mind` alone answers with `model` from now on (`set_harness_llm`): its own pick, kept in
    /// `picker.json` beside the one every mind follows, which it leaves as it was. "" puts the mind
    /// back on the one pick. It goes to the front of the recent list when it is a model.
    pub fn pick_model_for(&mut self, mind: &str, model: &str) {
        self.minds.entry(mind.to_string()).or_default().model = model.to_string();
        if !model.is_empty() {
            self.recent.retain(|m| m != model);
            self.recent.insert(0, model.to_string());
            self.recent.truncate(RECENT * 2);
        }
    }

    pub fn pick_effort(&mut self, mind: &str, effort: &str) {
        self.minds.entry(mind.to_string()).or_default().effort = effort.to_string();
    }
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/root"));
    home.join(".config/yantrik/picker.json")
}

pub fn load(path: &Path) -> Choices {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(path: &Path, choices: &Choices) -> Result<(), String> {
    let text = serde_json::to_string_pretty(choices).map_err(|e| e.to_string())?;
    let saved = crate::private_file::write(path, format!("{text}\n").as_bytes(), crate::private_file::Publish::Replace, || Ok(()));
    // The pick decides which model every mind's detail line names (#1162): list them afresh.
    yantrik_harness::host::detail::refresh_model_lines();
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pick_changes_the_model_for_every_mind_without_its_own() {
        let mut c = Choices::default();
        c.minds.insert("hermes".into(), MindChoice { model: "old/m".into(), effort: "high".into() });
        assert_eq!(c.of("hermes").model, "old/m");
        assert_eq!(c.of("pi").model, "");
        c.pick_model("mind", "groq/gpt-oss-120b");
        for mind in ["mind", "pi", "openclaw", "companion"] {
            assert_eq!(c.of(mind).model, "groq/gpt-oss-120b", "{mind}");
        }
        assert_eq!(c.of("hermes").model, "old/m", "a mind given its own model keeps it");
        assert_eq!(c.of("hermes").effort, "high", "effort stays each mind's own");
        assert_eq!(c.recent[0], "groq/gpt-oss-120b");
    }

    #[test]
    fn the_pick_for_the_mind_on_screen_replaces_its_own_model_and_a_pick_for_all_keeps_it() {
        let mut c = Choices::default();
        c.pick_model_for("hermes", "aig/qwen3.8:27b");
        c.pick_model_for("pi", "old/m");
        c.pick_model("hermes", "groq/gpt-oss-120b");
        assert_eq!(c.of("hermes").model, "groq/gpt-oss-120b", "the person's pick wins over the mind's own");
        assert_eq!(c.of("pi").model, "old/m", "another mind's own model stays");
        c.pick_model_for("hermes", "aig/qwen3.8:27b");
        c.pick_model("", "free/x");
        assert_eq!(c.of("hermes").model, "aig/qwen3.8:27b", "a pick for every mind keeps per-mind choices");
        assert_eq!(c.of("pi").model, "old/m");
    }

    #[test]
    fn a_mind_can_have_a_model_of_its_own_that_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("yantrik-choices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("picker.json");
        let mut c = Choices::default();
        c.pick_model("", "free-groq/openai/gpt-oss-20b");
        c.pick_model_for("hermes", "aig/qwen3.8:27b");
        assert_eq!(c.of("hermes").model, "aig/qwen3.8:27b");
        assert_eq!(c.of("pi").model, "free-groq/openai/gpt-oss-20b", "the others keep the one pick");
        std::fs::write(&file, serde_json::to_string(&c).unwrap()).unwrap();
        let back = load(&file);
        assert_eq!(back.of("hermes").model, "aig/qwen3.8:27b", "read again after a restart");
        c.pick_model_for("hermes", "");
        assert_eq!(c.of("hermes").model, "free-groq/openai/gpt-oss-20b", "empty puts it back on the one pick");
        let _ = std::fs::remove_dir_all(dir);
    }
}
