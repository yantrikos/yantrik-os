//! Agents — one pane per agent, with its work inside it.
//!
//! An agent is one conversation with one mind (`<harness>:<conversation>`). This module keeps every
//! agent the desktop knows of: its state, its session — the person's prompts, the mind's text and
//! thinking, one card per tool call with that call's own output inside it — and the details the
//! Agents screen counts. The screen (`wire::agents`, `agents.slint`) and every popped-out agent
//! window draw from this one store, so they cannot disagree. See
//! `design/agents-workspace-2026-09-23.md`.
//!
//! # Feeding it
//!
//! The store is fed through [`Agents`], from any thread:
//!
//! | call | who calls it |
//! |---|---|
//! | `upsert_agent(AgentMeta)` | the host, when a conversation starts |
//! | `open_turn(&id, prompt)` / `close_turn(&id, ok)` | the host, around each turn |
//! | `text(&id, delta)` | the host, for each `harness.chunk` |
//! | `event(&id, &Event, Provenance)` | the host's `Chunk::Event` (`Reported`); anything the shell saw itself (`Verified`) |
//! | `command_started / command_output / command_finished` | the agent terminal: `Jobs::on_output(agent, job, bytes)` and `Jobs::on_finish` (`Verified`, bytes as read off the PTY) |
//! | `set_state(&id, State)` | the host (`HarnessGone`) and the approval card (`WaitingForYou`) |
//! | `sync_waits(jobs, offers, lines)` | the shell's tick: terminal prompts and personal retry offers (`WaitingForYou`, #182) |
//! | `approval_asked / approval_answered / approval_settled` | `control_approvals`: a request carrying this agent's token, and how it came out ([`settle_approvals`]) |
//! | `remove_agent(&id)` | Close |
//!
//! Every turn the shell sends a mind passes through `feed`, which does the host's part: the
//! prompt, the text, the events, and — for a harness that writes only text — its trail lines.

// The agent catalog — roles work can be handed to — and the reach each role's agent is held to
// (design/desk-and-mind-2026-09-23.md, section 5).
pub mod catalog;
mod changes;
pub(crate) mod durable;
mod erasing;
pub mod feed;
pub mod handover;
pub mod handover_words;
#[cfg(test)]
mod handover_round2;
#[cfg(test)]
mod handover_round3;
#[cfg(test)]
mod handover_round4;
pub mod launch;
pub mod outside;
pub mod model;
pub mod progress;
mod saving;
pub mod reaches;
pub mod state;
pub mod stopped;
pub mod store;

use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use model::{AgentId, AgentMeta, ApprovalOutcome, CallState, Event, Provenance, RecipeOrigin, RoleMeta, State, Stream, Tab};
pub use erasing::Redactor;
pub use store::{RowKey, Store};

/// The title every popped-out agent window starts with, so the window list can tell an agent's
/// window from anything else a task might be named after.
pub const WINDOW_TITLE_PREFIX: &str = "Agent · ";

/// Where sessions are kept: `$XDG_DATA_HOME/yantrik/agents`, or `~/.local/share/yantrik/agents`.
pub fn dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")).join(".local").join("share")
        });
    data.join("yantrik").join("agents")
}

/// How often changed sessions are written out.
const SAVE_EVERY: Duration = Duration::from_secs(2);

/// The store, shared by everything in the shell that feeds it or draws it.
pub struct Agents {
    store: Mutex<Store>,
    dir: PathBuf,
    saved: Mutex<Instant>,
    /// Held while sessions are written.
    ///
    /// Lock order, everywhere: `disk` before `store`. Nothing takes `disk` while holding `store`.
    disk: Mutex<()>,
    /// How a disk that refuses is asked (`saving::Backoff`).
    trouble: Mutex<saving::Backoff>,
    /// The one save that may wait for the disk (`saving::Lane`).
    lane: saving::Lane,
    /// Raised when a holder of `store` lets go having changed it (`changes`).
    moved: Condvar,
}

static AGENTS: OnceLock<Agents> = OnceLock::new();

/// The shell's agents, loaded from disk the first time anything asks.
///
/// Under test, a directory of the test run's own: the agent terminal feeds this store from every
/// command a test runs, and a test must neither read the person's saved sessions nor write into
/// them.
pub fn store() -> &'static Agents {
    AGENTS.get_or_init(|| {
        #[cfg(not(test))]
        let dir = dir();
        #[cfg(test)]
        let dir = std::env::temp_dir().join(format!("yantrik-agents-under-test-{}", std::process::id()));
        // A run that ended before this one may have had the same pid and left its agents here;
        // a test run starts from an empty store, never from another run's.
        #[cfg(test)]
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::load(&dir, Box::new(model::now));
        // Every test in the binary shares this one store, many at once: under test it keeps them
        // all, so no test's agents are let go to make room for another's.
        #[cfg(test)]
        let store = store.keeping(usize::MAX);
        tracing::info!(agents = store.agents().len(), dir = %dir.display(), "Agents loaded");
        Agents { store: Mutex::new(store), dir, saved: Mutex::new(Instant::now()), disk: Mutex::new(()), trouble: Mutex::default(), lane: Default::default(), moved: Condvar::new() }
    })
}

impl Agents {
    fn lock(&self) -> changes::Held<'_> {
        changes::Held::new(self.store.lock().unwrap_or_else(|e| e.into_inner()), &self.moved)
    }

    // The input API. Each is the store's own, under the lock; see `store.rs` for the rules.

    pub fn upsert_agent(&self, meta: AgentMeta) {
        self.lock().upsert_agent(meta)
    }

    pub fn remove_agent(&self, id: &AgentId) -> bool {
        crate::turn_now::end(&id.0);
        self.lock().remove_agent(id)
    }

    pub fn open_turn(&self, id: &AgentId, prompt: &str) {
        self.lock().open_turn(id, prompt)
    }

    pub fn open_submission(&self, id: &AgentId, prompt: &str, key: Option<&str>, lens: bool) {
        if let Some(key) = key {
            self.lock().open_saved(id, prompt, key, lens);
            if lens {
                crate::turn_now::begin(&id.0, id.harness());
            }
        } else if lens {
            self.open_chat_turn(id, prompt);
        } else {
            self.open_turn(id, prompt);
        }
    }

    /// A word of `id`'s chat is on its way to attach number `attach` of its harness (`Store::note_attach`).
    pub fn note_attach(&self, id: &AgentId, attach: u64) {
        self.lock().note_attach(id, attach);
    }

    /// The turn just opened for `id` was asked by a program and does not stand in the chat on the screen.
    pub fn mark_outside(&self, id: &AgentId) {
        self.lock().mark_outside(id);
    }

    /// New chat (`Store::new_conversation`): `owed` is the agent whose mind is sent `/new`, and whether the person pressed for it.
    pub fn new_conversation(&self, active: Option<&AgentId>, by_press: bool) {
        self.lock().new_conversation(active, by_press);
        // The fence is read back by the next start of the shell: it is not left for the timer, which a crash could beat (#2128), and it is
        // flushed to the disk.
        self.save_now(true);
    }

    /// The mind of `id` has answered the `/new` sent for `chat` (`Store::new_confirmed`). When the person pressed for it, `forget_reads` takes the old chat's
    /// private reads away: now that the mind has forgotten the chat, and not before.
    pub fn new_confirmed(&self, id: &AgentId, chat: u64, forget_reads: impl FnOnce()) {
        let by_press = self.lock().new_confirmed(id, chat);
        if by_press == Some(true) {
            forget_reads();
        }
        self.save_now(true);
    }

    /// A turn of the person's chat with a mind (the Lens): listed in Agents only if it does work.
    pub fn open_chat_turn(&self, id: &AgentId, prompt: &str) {
        self.lock().open_chat_turn(id, prompt);
        // The person sent: the gateway's "now" has this harness's turn open until it ends (#1407).
        crate::turn_now::begin(&id.0, id.harness());
    }

    pub fn text(&self, id: &AgentId, delta: &str) {
        self.lock().text(id, delta)
    }

    pub fn event(&self, id: &AgentId, event: &Event, provenance: Provenance) {
        self.lock().event(id, event, provenance)
    }

    pub fn close_turn(&self, id: &AgentId, ok: bool) {
        let ended = {
            let mut store = self.lock();
            store.close_turn(id, ok);
            store.agent(id).and_then(|a| a.turns.last()).filter(|t| !t.open()).map(|t| (t.n, t.started))
        };
        // The turn is tied to the call it ended on, so a restored bubble names that call's model.
        if let Some((n, started)) = ended {
            crate::answered_turns::stamp(id, n, started);
        }
        crate::turn_now::end(&id.0);
    }

    pub fn close_turn_stopped(&self, id: &AgentId) {
        self.lock().close_turn_stopped(id);
        crate::turn_now::end(&id.0);
    }

    pub fn set_state(&self, id: &AgentId, state: State) {
        self.lock().set_state(id, state)
    }

    pub fn sync_waits(
        &self,
        jobs: &[AgentId],
        offers: &std::collections::HashMap<AgentId, String>,
        lines: &std::collections::HashMap<AgentId, String>,
    ) {
        self.lock().sync_waits(jobs, offers, lines)
    }

    pub fn command_started(&self, id: &AgentId, job: &str, command: &str, cwd: &str) {
        self.lock().command_started(id, job, command, cwd)
    }

    pub fn command_output(&self, id: &AgentId, job: &str, bytes: &[u8]) {
        self.lock().command_output(id, job, bytes)
    }

    pub fn command_finished(&self, id: &AgentId, job: &str, command: &str, exit_code: Option<i32>, killed: bool) {
        self.lock().command_finished(id, job, command, exit_code, killed)
    }

    pub fn trail_call(&self, id: &AgentId, call: &crate::trail::ToolCall) {
        self.lock().trail_call(id, call)
    }

    /// See [`Store::not_carried_on`].
    pub fn not_carried_on(&self, id: &AgentId) {
        self.lock().not_carried_on(id)
    }

    pub fn note(&self, id: &AgentId, text: &str) {
        self.lock().note(id, text)
    }

    pub fn restart_reply(&self, id: &AgentId) {
        self.lock().restart_reply(id)
    }

    pub fn replace_text(&self, id: &AgentId, text: &str) {
        self.lock().replace_text(id, text)
    }

    pub fn approval_asked(&self, id: &AgentId, request: &str, what: &str) {
        self.lock().approval_asked(id, request, what)
    }

    pub fn approval_answered(&self, id: &AgentId, request: &str, allowed: bool) {
        self.lock().approval_answered(id, request, allowed)
    }

    pub fn approval_settled(&self, id: &AgentId, request: &str, outcome: ApprovalOutcome, record: &str) {
        self.lock().approval_settled(id, request, outcome, record)
    }

    pub fn question_answered(&self, id: &AgentId, request: &str, answer: &str) -> bool {
        self.lock().question_answered(id, request, answer)
    }

    pub fn question_closed(&self, id: &AgentId, request: &str, why: &str) {
        self.lock().question_closed(id, request, why)
    }

    /// Read the store. Keep it short: every feeder waits on the same lock.
    pub fn read<R>(&self, f: impl FnOnce(&Store) -> R) -> R {
        f(&self.lock())
    }

    /// See [`Store::poke`].
    pub fn poke(&self) {
        self.lock().poke()
    }

    pub fn revision(&self) -> u64 {
        self.lock().revision()
    }

    /// Write out what changed, at most every [`SAVE_EVERY`], and after a failed save less often (`saving::Backoff`). The files are
    /// written off the lock and off the UI thread.
    pub fn save_if_due(&self) {
        {
            let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
            if saved.elapsed() < SAVE_EVERY {
                return;
            }
            *saved = Instant::now();
        }
        let revision = self.revision();
        if !self.trouble.lock().unwrap_or_else(|e| e.into_inner()).due(Instant::now(), revision) {
            return;
        }
        self.save_now(false);
    }

    /// The last save, at a clean end of the shell: what changed in the last seconds is flushed to the disk, and the end waits for it for
    /// `wait` at most, however the disk answers.
    pub fn save_last(&self, wait: Duration) {
        if saving::within(wait, || store().write_once(true)).is_none() {
            tracing::warn!("The last save of the agents' sessions did not finish in time");
        }
    }

    /// Write out what changed, now: New chat does not wait for the timer or for a failed disk's wait; it is flushed (`durable`).
    ///
    /// What is written is taken on the writing thread, under the disk's lock (`saving::take_and_write`), so that a copy taken earlier is
    /// never written after a newer one. An erasure holds the same lock and the store's, so a copy is taken wholly before it or wholly
    /// after it, and never holds the words it erased.
    fn save_now(&self, durable: bool) {
        // A New chat asks even when nothing is unsaved: an ordinary save may have taken its change a moment ago, and that one is not flushed.
        if !(durable || self.lock().has_unsaved()) || !self.lane.ask(durable) {
            return;
        }
        let started = std::thread::Builder::new().name("agents-save".into()).spawn(move || {
            let agents = store();
            while {
                agents.write_once(agents.lane.take_durable());
                agents.lane.go_on()
            } {}
        });
        if started.is_err() {
            self.lane.go_on();
        }
    }

    /// One write of what changed, as the saving thread and the last save do it.
    fn write_once(&self, durable: bool) {
        let dir = &self.dir;
        // Tried again at the next try, and at each one until it works: the fence of a New chat is on the disk or it is nothing (#2128).
        let saved = saving::take_and_write(&self.disk, dir, durable, || self.lock().take_dirty(dir), |deletes| self.lock().mark_all_dirty(deletes, dir));
        let mut trouble = self.trouble.lock().unwrap_or_else(|e| e.into_inner());
        match saved {
            saving::Saved::Nothing => {}
            saving::Saved::Written => {
                if trouble.worked() {
                    tracing::info!(dir = %dir.display(), "The agents' sessions are saved again");
                }
            }
            saving::Saved::Failed(e) => {
                if durable {
                    self.lane.still_wanted();
                }
                if trouble.failed(Instant::now(), self.revision()) {
                    tracing::warn!(error = %e, dir = %dir.display(), "Could not save the agents' sessions; trying again, less and less often");
                }
            }
        }
    }
}

/// Bring every agent's waiting approvals up to date with the shell's approval store — the one
/// place a request is answered, whichever card the person pressed, the Lens's or the pane's.
/// `status_of` says where one request stands: `None` while it is still waiting, or how it came
/// out and the line it leaves. `control_approvals` calls this each time it redraws the cards, so
/// an answer, an expiry and a withdrawal all reach the pane on the same tick they reach the Lens.
///
/// The store's lock is not held while `status_of` runs: that reads the approval store, and
/// nothing holds both locks at once.
pub fn settle_approvals(status_of: impl Fn(&str) -> Option<(ApprovalOutcome, String)>) {
    let waiting: Vec<(AgentId, String)> = store().read(|s| {
        s.agents()
            .iter()
            .flat_map(|a| a.pending_approvals.iter().map(move |r| (a.meta.id.clone(), r.clone())))
            .collect()
    });
    for (agent, request) in waiting {
        if let Some((outcome, record)) = status_of(&request) {
            store().approval_settled(&agent, &request, outcome, &record);
        }
    }
}

/// The fields of an agent's `describe shell` entry that are the person's: what they asked it
/// (`title`), what it says it is doing, the commands it ran and the files it touched, what is
/// waiting on the person for it, and what they had erased. Another mind reading `describe` is told none of them — only that
/// the agent exists, which mind it is, how it stands and the counts — the same boundary as
/// `read_agent`, which lets an agent read itself and the agents it started, and nothing else.
pub const PERSONS_FIELDS: [&str; 8] = ["reply_warning", "title", "status", "commands", "files", "pending_approvals", "running_jobs", "erased"];

/// `for_describe`'s answer as an agent may read it: each entry with [`PERSONS_FIELDS`] taken out
/// and marked `private`.
pub fn for_describe_by_an_agent() -> serde_json::Value {
    let mut view = for_describe();
    if let Some(agents) = view["agents"].as_array_mut() {
        for entry in agents.iter_mut() {
            if let Some(map) = entry.as_object_mut() {
                for field in PERSONS_FIELDS {
                    map.remove(field);
                }
                map.insert("private".into(), "the person's; an agent reads its own session with read_agent".into());
            }
        }
    }
    view
}

/// What `describe shell` says under `agents`: the counts per tab, and one entry per agent with its
/// state, whether it is waiting on the person, the commands the shell is running for it now, when
/// it last did anything, and what it has done.
pub fn for_describe() -> serde_json::Value {
    // Read before the store's lock is taken: the terminal has its own.
    let running = crate::control_agent_terminal::running_jobs();
    let now = model::now();
    store().read(|s| s.describe(&running, now))
}

impl Store {
    fn describe(&self, running: &[(AgentId, serde_json::Value)], now: u64) -> serde_json::Value {
        let counts = self.counts();
        let agents: Vec<serde_json::Value> = self
            .list(Tab::All, None)
            .iter()
            .filter_map(|id| self.agent(id).map(|a| (a, self.details(id).unwrap_or_default())))
            .map(|(a, d)| {
                let jobs: Vec<&serde_json::Value> =
                    running.iter().filter(|(agent, _)| agent == &a.meta.id).map(|(_, job)| job).collect();
                let waiting_for_input = jobs.iter().any(|j| j["waiting_for_input"] == true);
                // A closed turn clears live status. Keep the warning visible
                // for this reply, including notes saved with the old prefix.
                let reply_warning = a.turns.last().and_then(|turn| turn.items.iter().find_map(|item| match item {
                    model::Item::Note(s) if s.contains(yantrik_harness::host::model_calls::INTERRUPTED) =>
                        Some(yantrik_harness::host::model_calls::INTERRUPTED),
                    _ => None,
                }));
                serde_json::json!({
                    "id": a.meta.id,
                    "mind": a.meta.mind,
                    "title": a.meta.title,
                    "state": a.state.key(),
                    "since": a.since,
                    "status": a.retry.as_deref().or(reply_warning).unwrap_or(&a.status),
                    "retry_available": a.retry.is_some(),
                    "reply_warning": reply_warning,
                    // Waiting on the person: an approval card up for it, or one of its commands
                    // sitting at a prompt only the person can answer.
                    "needs_you": a.state == State::WaitingForYou || !a.pending_approvals.is_empty() || waiting_for_input,
                    "pending_approvals": a.pending_approvals,
                    // The commands the shell is running for it right now — its own terminal's.
                    "running_jobs": jobs,
                    // When anything last happened to it, and how long ago.
                    "last_activity": a.touched,
                    "last_activity_secs_ago": now.saturating_sub(a.touched),
                    "parent": a.meta.parent,
                    // The catalog role it was started as (`hand_off`), what it may touch and its
                    // budget — or null for an agent started on a mind alone.
                    "role": a.meta.role.as_ref().map(|r| serde_json::json!({
                        "id": r.id, "name": r.name, "reach": r.reach,
                        "budget": { "turns": r.turns, "minutes": r.minutes },
                    })),
                    // The recipe that handed it the work (an Agent step), or null.
                    "recipe": a.meta.recipe.as_ref().map(|r| serde_json::json!({ "id": r.id, "name": r.name })),
                    // Who it works for, as its row and its approval cards say it.
                    "on_behalf": a.meta.on_behalf(),
                    "children": self.children_of(&a.meta.id),
                    "turns": d.turns,
                    "calls": d.calls,
                    "failed_calls": d.failed_calls,
                    // What the shell itself ran, never what a harness says it ran.
                    "commands": d.commands.iter().map(|(line, exit, state)| serde_json::json!({
                        "command": line, "exit_code": exit, "state": state.key(),
                    })).collect::<Vec<_>>(),
                    "files": d.files,
                    "approvals": { "asked": d.approvals_asked, "answered": d.approvals_answered },
                    "one_conversation": !a.meta.conversations,
                    // What was erased at the person's request: how many places and when, never
                    // the words ("Erased 3 places at your request.").
                    "erased": a.erasures.iter().map(|e| serde_json::json!({
                        "request": e.request, "places": e.places, "at": e.at, "said": e.line(),
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        serde_json::json!({
            "active": counts[0],
            "needs_you": counts[1],
            "complete": counts[2],
            "all": counts[3],
            "agents": agents,
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use serde_json::json;

    /// A chat reply links to its run only when the turn did work: talk stays with the chat.
    #[test]
    fn a_chat_reply_links_to_its_run_only_when_it_did_work() {
        let _serial = crate::turn_now::serial();
        let mind = AgentId::new("chatlink", AgentId::MAIN);
        store().open_chat_turn(&mind, "thanks!");
        store().text(&mind, "Any time.");
        assert_eq!(feed::chat_run(&mind), None, "talk: no run to link to");
        store().close_turn(&mind, true);
        store().open_chat_turn(&mind, "build a small game");
        store().event(
            &mind,
            &Event::ToolStart { call: "c1".into(), name: "os_act".into(), target: "editor".into(), args: json!({}) },
            Provenance::Reported,
        );
        assert_eq!(feed::chat_run(&mind).as_deref(), Some("chatlink:main#2"), "work: its run");
        // Leave no turn open in the process-global turn state for the tests after this one (#1453).
        store().close_turn(&mind, true);
    }

    /// Another mind reading `describe` learns that an agent exists and how it stands — never what
    /// the person asked it, the commands it ran, the files it touched or what waits on the person.
    #[test]
    fn an_agent_reading_describe_is_told_none_of_the_persons_fields() {
        let pi = AgentId::new("pi", "c-private");
        store().open_turn(&pi, "Lunch with Sam, 12:30");
        store().approval_asked(&pi, "appr-private", "calendar.new_event");
        let described = for_describe_by_an_agent();
        let entry = described["agents"]
            .as_array()
            .and_then(|all| all.iter().find(|a| a["id"] == "pi:c-private"))
            .unwrap_or_else(|| panic!("pi is still listed: {described}"))
            .clone();
        for field in PERSONS_FIELDS {
            assert!(entry.get(field).is_none(), "{field} reached an agent: {entry}");
        }
        assert!(!entry.to_string().contains("Lunch with Sam"), "{entry}");
        assert_eq!(entry["mind"], "pi");
        assert_eq!(entry["needs_you"], true, "how it stands is not private");
        assert!(entry["private"].as_str().unwrap().contains("read_agent"));
        // The person's own describe is unchanged.
        let theirs = for_describe();
        assert!(theirs.to_string().contains("Lunch with Sam, 12:30"));
    }

    #[test]
    fn a_legacy_interruption_warns_only_for_the_affected_reply() {
        let mut s = Store::new();
        let id = AgentId("hermes:c-cut".into());
        let why = yantrik_harness::host::model_calls::INTERRUPTED;
        s.open_turn(&id, "count");
        s.note(&id, &format!("The turn failed: {why}"));
        s.close_turn(&id, false);
        assert!(s.transcript(&id, 1).unwrap().contains(why));
        let view = s.describe(&[], model::now());
        assert_eq!(view["agents"][0]["reply_warning"], why);
        assert_eq!(view["agents"][0]["status"], why);
        assert!(PERSONS_FIELDS.contains(&"reply_warning"));
        assert!(PERSONS_FIELDS.contains(&"status"));
        s.open_turn(&id, "something else");
        let next = s.describe(&[], model::now());
        assert!(next["agents"][0]["reply_warning"].is_null());
        assert_ne!(next["agents"][0]["status"], why);
    }

    #[test]
    fn describe_shows_a_retry_without_its_press_key() {
        let mut s = Store::new();
        let id = AgentId("pi:c-retry".into());
        s.open_turn(&id, "count");
        let line = "Pi stopped before it started any action.";
        let lines = [(id.clone(), line.into())].into();
        s.sync_waits(&[], &[(id.clone(), "secret-key".into())].into(), &lines);
        let view = s.describe(&[], model::now());
        let row = &view["agents"][0];
        assert_eq!(row["state"], "waiting_for_you");
        assert_eq!(row["status"], line);
        assert_eq!(row["needs_you"], true);
        assert_eq!(row["retry_available"], true);
        assert_eq!(view["needs_you"], 1);
        assert!(!view.to_string().contains("secret-key"));
        s.sync_waits(&[], &Default::default(), &lines);
        let after = s.describe(&[], model::now());
        assert_eq!(after["agents"][0]["retry_available"], false);
        assert_eq!(after["needs_you"], 0);
    }

    /// `describe shell` → `agents`: each agent's id, mind, title and state, whether it needs the
    /// person, the commands the shell is running for it now, when it last did anything, and the
    /// agents it started — and never a token.
    #[test]
    fn describe_says_who_needs_you_what_runs_and_when_it_last_did_anything() {
        let _account = crate::test_home::AccountHome::new("describe");
        let pi = AgentId::new("pi", "c-describe");
        let kid = AgentId::new("pi", "c-describe-kid");
        store().open_turn(&pi, "tidy the photos folder");
        let mut meta = AgentMeta::new(kid.clone(), "pi");
        meta.parent = Some(pi.clone());
        meta.role = catalog::Catalog::from_layers(&catalog::SHIPPED, &[]).find("reviewer").map(|r| r.meta());
        store().upsert_agent(meta);
        store().approval_asked(&pi, "appr-describe", "files.move");
        let jobs = crate::control_agent_terminal::jobs();
        let job = jobs.start(&pi, "sleep 30", None).unwrap();

        let described = for_describe();
        let entry = described["agents"]
            .as_array()
            .and_then(|all| all.iter().find(|a| a["id"] == "pi:c-describe"))
            .unwrap_or_else(|| panic!("pi is not listed: {described}"))
            .clone();
        assert_eq!((entry["mind"].clone(), entry["title"].clone()), (json!("pi"), json!("tidy the photos folder")));
        assert_eq!(entry["state"], "waiting_for_you", "{entry}");
        assert_eq!(entry["needs_you"], true, "{entry}");
        assert_eq!(entry["pending_approvals"], json!(["appr-describe"]));
        assert!(
            entry["running_jobs"].as_array().unwrap().iter().any(|j| j["job"] == job.0.as_str() && j["command"] == "sleep 30"),
            "{entry}"
        );
        assert!(entry["last_activity"].as_u64().is_some_and(|t| t > 1_700_000_000), "{entry}");
        assert!(entry["last_activity_secs_ago"].as_u64().is_some_and(|s| s < 60), "{entry}");
        assert_eq!(entry["children"], json!(["pi:c-describe-kid"]));
        assert!(entry["role"].is_null(), "an agent started on a mind alone has no role: {entry}");
        let kid_entry = described["agents"].as_array().unwrap().iter().find(|a| a["id"] == "pi:c-describe-kid").unwrap();
        assert_eq!((kid_entry["parent"].clone(), kid_entry["needs_you"].clone()), (json!("pi:c-describe"), json!(false)));
        assert_eq!(kid_entry["role"]["name"], "Reviewer", "each agent says its role: {kid_entry}");
        assert_eq!(kid_entry["role"]["reach"], "editor, documents and notes · at most safe");
        assert_eq!(kid_entry["role"]["budget"], json!({"turns": 4, "minutes": 15}));
        assert!(!described.to_string().contains("agent_token"), "{described}");
        jobs.kill(&pi, &job).unwrap();
    }

    /// An erasure rewrites the agent's saved session before it returns, shows in `describe` as a
    /// count and never the words.
    #[test]
    fn an_erasure_is_on_disk_when_it_returns_and_describe_says_how_many_places() {
        let _serial = crate::turn_now::serial();
        use yantrik_harness::host::ShellErasure;
        use yantrik_harness::redact::{Needle, MARKER};
        let pi = AgentId::new("erasing", "c-e1");
        store().open_turn(&pi, "my sister is Priya");
        store().text(&pi, "Noted, Priya.");
        store().close_turn(&pi, true);
        let needles = [Needle::of("Priya")];
        let done = store()
            .redact(&pi, &ShellErasure { request_id: "forget-1", needles: &needles, places_in_runs: 1 })
            .unwrap();
        assert_eq!(done.places, 3, "the prompt, the title and the reply");

        let saved = std::fs::read_to_string(store::file_for(&store().dir, &pi)).unwrap();
        assert!(!saved.contains("Priya"), "{saved}");
        assert!(saved.contains(MARKER));
        let described = for_describe();
        let entry = described["agents"].as_array().unwrap().iter().find(|a| a["id"] == "erasing:c-e1").unwrap().clone();
        assert_eq!(entry["erased"][0]["places"], 4);
        assert_eq!(entry["erased"][0]["said"], "Erased 4 places at your request.");
        assert!(!described.to_string().contains("Priya"));
        let by_an_agent = for_describe_by_an_agent();
        let entry = by_an_agent["agents"].as_array().unwrap().iter().find(|a| a["id"] == "erasing:c-e1").unwrap().clone();
        assert!(entry.get("erased").is_none(), "what the person had erased is theirs");
    }
}
