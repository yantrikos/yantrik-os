//! Which tokens were made for a turn that was heard with no key pressed, or that came from a phone,
//! kept over a restart of the shell (#2112).
//!
//! A harness outlives the shell and brings its token back. The host no longer knows what it was made
//! for, so the strict ones are in a small file beside the taint scopes, where the mind account cannot
//! write, before they are handed out. A token that is not in it is as a program's: a person who only
//! types is asked nothing more after a restart. A file that is there and cannot be read says nothing
//! of any token, so then every one that comes back counts as heard.
//!
//! The file holds digests and names of agents. No token, no words, and nothing of it in a log.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde::{Deserialize, Serialize};
use yantrik_harness::host::Witness;
use yantrik_ipc_transport::reach::token_digest;
use yantrik_talk::Origin;

use crate::agents::{reaches, AgentId};

const FILE: &str = "asked-tokens.json";
/// The most agents kept. The host has six alive; the rest are ones whose harness went with no word.
const AGENTS_MOST: usize = 32;
/// And the most of its tokens: what the host still knows of it, and as many from before a restart.
const TOKENS_MOST: usize = 66;
const RECIPES_MOST: usize = 64;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Token {
    sha256: String,
    asked: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Agent {
    agent: String,
    tokens: Vec<Token>,
}

/// An agent that started a recipe in such a turn: the recipe's agents begin later.
#[derive(Clone, Serialize, Deserialize)]
struct Recipe {
    agent: String,
    asked: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Book {
    agents: Vec<Agent>,
    #[serde(default)]
    recipes: Vec<Recipe>,
}

struct Open {
    book: Book,
    /// The file was there and could not be read.
    lost: bool,
}

pub struct Kept {
    path: PathBuf,
    is_mind: fn(u32) -> bool,
    open: Mutex<Option<Open>>,
}

/// An origin as the file has it. A word this desktop does not know is the strict one.
fn origin(word: &str) -> Origin {
    Origin::parse(word).unwrap_or_default()
}

fn strict(origin: Origin) -> bool {
    origin >= Origin::Heard
}

/// The shell's own, one for its life.
pub fn shell() -> Arc<Kept> {
    static KEPT: OnceLock<Arc<Kept>> = OnceLock::new();
    // A test never writes the person's.
    #[cfg(test)]
    let path = || std::env::temp_dir().join(format!("{}-{FILE}", std::process::id()));
    #[cfg(not(test))]
    let path = || crate::taint_scope::beside(FILE);
    KEPT.get_or_init(|| Arc::new(Kept::at(path(), yantrik_ipc_transport::mind_door::is_mind))).clone()
}

impl Kept {
    /// `is_mind`: whether a uid is the mind account's. A test names its own.
    pub fn at(path: PathBuf, is_mind: fn(u32) -> bool) -> Kept {
        Kept { path, is_mind, open: Mutex::new(None) }
    }

    fn open(&self) -> MutexGuard<'_, Option<Open>> {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        open.get_or_insert_with(|| {
            let read = match std::fs::read(&self.path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
                Err(_) => None,
                Ok(text) => serde_json::from_slice(&text).ok(),
            };
            if read.is_none() {
                tracing::warn!("what was kept of the minds' tokens cannot be read: every one that comes back counts as heard");
            }
            Open { lost: read.is_none(), book: read.unwrap_or_default() }
        });
        open
    }

    /// Write `book`, and only then hold it as what is kept.
    fn write(&self, open: &mut Open, mut book: Book) -> std::io::Result<()> {
        let extra = book.agents.len().saturating_sub(AGENTS_MOST);
        book.agents.drain(..extra);
        let extra = book.recipes.len().saturating_sub(RECIPES_MOST);
        book.recipes.drain(..extra);
        write_atomically(&self.path, &serde_json::to_vec(&book).map_err(std::io::Error::other)?)?;
        open.book = book;
        Ok(())
    }

    /// The strict ones of an agent's tokens, newest first, before those that were kept of it already:
    /// after a restart the host knows only the one it was shown. `None`: the agent ended.
    fn keep_strict(&self, agent: &str, tokens: Option<Vec<Token>>) -> Result<(), String> {
        let mut held = self.open();
        let open = held.as_mut().expect("opened above");
        let before = open.book.agents.iter().find(|a| a.agent == agent).map(|a| a.tokens.clone()).unwrap_or_default();
        let tokens = tokens.map_or_else(Vec::new, |mut tokens| {
            let older = before.iter().filter(|old| !tokens.iter().any(|t| t.sha256 == old.sha256)).cloned().collect::<Vec<_>>();
            tokens.extend(older);
            tokens.truncate(TOKENS_MOST);
            tokens
        });
        if before == tokens {
            return Ok(());
        }
        let mut book = open.book.clone();
        book.agents.retain(|a| a.agent != agent);
        if !tokens.is_empty() {
            book.agents.push(Agent { agent: agent.to_string(), tokens: tokens.clone() });
        }
        // A write that only forgets may fail: what stays in the file is too strict, never too loose.
        match self.write(open, book) {
            Err(_) if !tokens.iter().all(|t| before.contains(t)) => {
                tracing::error!("how a turn was asked could not be kept, so it is not given to the mind");
                Err("how this was asked could not be kept".into())
            }
            _ => Ok(()),
        }
    }

    /// `agent` starts a recipe in a turn that was asked so. An `Err`, and it must not be started.
    pub fn keep_recipe(&self, agent: &str, asked: Origin) -> Result<(), String> {
        let mut held = self.open();
        let open = held.as_mut().expect("opened above");
        let now = open.book.recipes.iter().find(|r| r.agent == agent).map(|r| origin(&r.asked));
        let asked = now.map_or(asked, |was| was.inherit(asked));
        if !strict(asked) || now == Some(asked) {
            return Ok(());
        }
        let mut book = open.book.clone();
        book.recipes.retain(|r| r.agent != agent);
        book.recipes.push(Recipe { agent: agent.to_string(), asked: asked.as_str().into() });
        self.write(open, book).map_err(|_| "how this was asked could not be kept, so nothing was started.".to_string())
    }

    /// How the strictest of the recipes was asked that `agent` started.
    pub fn of_recipes(&self, agent: &str) -> Origin {
        let held = self.open();
        let open = held.as_ref().expect("opened above");
        match open.book.recipes.iter().find(|r| r.agent == agent) {
            Some(recipe) => origin(&recipe.asked),
            None if open.lost => Origin::Heard,
            None => Origin::Program,
        }
    }
}

impl Witness for Kept {
    fn mind_account(&self, uid: u32) -> bool {
        (self.is_mind)(uid)
    }

    fn keep(&self, agent: &AgentId, tokens: &[(String, Origin)]) -> Result<(), String> {
        // What a role may touch hangs on the tokens too, and is on a new one before it is handed out.
        reaches::rekeyed(agent, &tokens.iter().map(|(token, _)| token.clone()).collect::<Vec<_>>())?;
        let strict = tokens.iter().filter(|(_, o)| strict(*o));
        self.keep_strict(&agent.0, Some(strict.map(|(token, o)| Token { sha256: token_digest(token), asked: o.as_str().into() }).collect()))
    }

    fn kept(&self, agent: &AgentId, token: &str) -> Origin {
        let digest = token_digest(token);
        let lost = {
            let held = self.open();
            let open = held.as_ref().expect("opened above");
            if let Some(found) = open.book.agents.iter().flat_map(|a| &a.tokens).find(|t| t.sha256 == digest) {
                return origin(&found.asked);
            }
            open.lost
        };
        if !lost {
            return Origin::Program;
        }
        // Into the file that takes the place of the lost one, so that it is heard after the next restart too.
        let _ = self.keep_strict(&agent.0, Some(vec![Token { sha256: digest, asked: Origin::Heard.as_str().into() }]));
        Origin::Heard
    }

    fn ended(&self, agent: &AgentId) {
        let _ = self.keep_strict(&agent.0, None);
    }
}

fn write_atomically(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let partial = path.with_extension(format!("json.{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&partial)?;
    file.write_all(text)?;
    file.sync_all()?;
    std::fs::rename(&partial, path)
}

#[cfg(test)]
#[path = "asked_kept_tests.rs"]
mod tests;
