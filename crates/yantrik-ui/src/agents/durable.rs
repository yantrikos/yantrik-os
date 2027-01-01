//! Durable admission at the shell boundary. A saved prompt belongs to the
//! shell, not to the harness journal or its bounded conversation history.

mod vault;
mod storage;
mod recovery;
pub(crate) use recovery::{saved_notice, take_restored};
use recovery::Display;
pub(super) mod erase;
mod policy;

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use yantrik_harness::host::durable::{Inputs, Parent, Resolution, Target};
use yantrik_harness::protocol::{Origin, TurnOptions};
use yantrik_harness::run_store::{
    self, AcceptError, Authority, ParentLink, RunStore, StoredReach, Submission, Task, TaskLink, TaskSpec,
};
use yantrik_harness::{Answer, Host, Turn};
use yantrik_ipc_transport::reach::{token_digest, Reach};

use super::{catalog::Catalog, model, reaches, AgentId, AgentMeta, RecipeOrigin, RoleMeta};
use policy::Binding;
use vault::Vault;

#[derive(Serialize, Deserialize)]
struct Envelope {
    #[serde(default)]
    display: Option<Display>,
    key: String,
    binding: Binding,
    agent: AgentId,
    parent: Option<AgentId>,
    recipe: Option<RecipeOrigin>,
    role: Option<RoleMeta>,
    version: String,
    reach: Option<Reach>,
    labels: Vec<String>,
    started: u64,
    deadline: Option<i64>,
    title: String,
    text: String,
    context: Option<String>,
    origin: Option<Origin>,
    options: Option<TurnOptions>,
    /// How it was asked, for the token of the turn it will be after a restart of the shell.
    #[serde(default)]
    asked: Option<String>,
}

/// An input with no word of it was saved before the desktop told these apart: as a program's. A word
/// it does not know is no witness.
fn asked_in(word: Option<&str>) -> yantrik_talk::Origin {
    word.map_or(yantrik_talk::Origin::Program, |word| yantrik_talk::Origin::parse(word).unwrap_or_default())
}

use storage::Owner;

pub(crate) fn install(host: Host, dir: PathBuf) -> Host {
    host.with_retryable_runs(Arc::new(Owner::new(dir)))
}

pub(crate) fn recovery_notice(host: &Host) -> Option<String> {
    host.input_owner().and_then(owner)?.take_notice()
}

fn owner(inputs: &dyn Inputs) -> Option<&Owner> {
    (inputs as &dyn Any).downcast_ref()
}

/// Collect after first claim, Stop, or failed acceptance. An unclean shutdown
/// is reconciled before the next host opens. An idle desktop does no SQL.
pub(crate) fn sweep(host: &Host) {
    if let Some(owner) = host.input_owner().and_then(owner) {
        let retired = host.take_retired_inputs();
        if let Some(db) = host.run_store() {
            owner.recovery.settle_stops(&db, retired);
        }
        owner.sweep(retired);
    }
}

pub(super) fn verify_parent(host: &Host, parent: Option<&AgentId>) -> Result<Option<Parent>, String> {
    let Some(parent) = parent.filter(|_| host.input_owner().is_some()) else { return Ok(None) };
    let token = yantrik_app_runtime::control::agent_token()
        .ok_or("A child needs its parent's verified turn.")?;
    let proof = host.parent_flight(parent, &token).ok_or("The parent has no single live turn.")?;
    Ok(Some(proof))
}

pub(crate) fn send_visible(
    host: &Host, meta: &AgentMeta, input: Turn, parent: Option<&Parent>, role_digest: Option<&str>,
    prompt: &str, lens: bool,
) -> Result<(Answer, Option<String>), String> {
    let display = Display { prompt: prompt.to_owned(), mind: meta.mind.clone(), lens };
    submit(host, meta, input, parent, role_digest, Some(display))
}

fn submit(
    host: &Host, meta: &AgentMeta, input: Turn, parent: Option<&Parent>, role_digest: Option<&str>,
    display: Option<Display>,
) -> Result<(Answer, Option<String>), String> {
    if host.input_owner().is_none() {
        return host.send_to(&meta.id, input).map(|answer| (answer, None));
    }
    let mut key = None;
    let answer = host.send_staged(&meta.id, parent, input.witness(), |target, inputs| {
        let owner = owner(inputs).ok_or(AcceptError::Invalid("the shell input owner is unavailable"))?;
        let submission = owner.stage_for(target, input, meta, parent, role_digest, display)?;
        key = Some(submission.key.clone());
        Ok(submission)
    })?;
    Ok((answer, key))
}

fn unavailable() -> AcceptError {
    AcceptError::Storage("could not save the shell input".into())
}

fn scope(id: &AgentId) -> String {
    format!("shell-v1/{id}")
}

impl Owner {
    fn stage_for(
        &self, target: &Target, turn: Turn, meta: &AgentMeta, parent: Option<&Parent>, expected: Option<&str>,
        display: Option<Display>,
    ) -> Result<Submission, AcceptError> {
        let (vault, db) = self.storage().ok_or_else(unavailable)?;
        let binding = Binding::capture(target)?;
        let held = reaches::lookup(&target.token);
        let version = policy::verify_role(meta, held.as_ref(), expected, turn.is_remote())?;
        let reach = policy::stored(held.as_ref());
        let key = yantrik_harness::random_hex(16).map_err(AcceptError::Storage)?;
        let mode = crate::mind_mode::current().as_str().to_owned();
        let started = if meta.started == 0 { model::now() } else { meta.started };
        let deadline = meta.role.as_ref().map(|r| {
            (started as i64).saturating_mul(1000).saturating_add(i64::from(r.minutes) * 60_000)
        });
        let asked = turn.witness().origin;
        let mut labels = Vec::new();
        let previous = if let Some(parent) = parent {
            Some(db.turn(parent.run_id())?.ok_or(AcceptError::NoSuchParent(parent.run_id()))?)
        } else if meta.id.conversation() != AgentId::MAIN {
            db.last_turn(meta.id.harness(), meta.id.conversation())?
        } else {
            None
        };
        if meta.parent.is_some() && previous.is_none() {
            return Err(AcceptError::Invalid("the original delegation cannot be verified"));
        }
        if let Some(role) = &meta.role {
            let used = db.delivered_before(meta.id.harness(), meta.id.conversation(), i64::MAX as u64)?;
            if used >= u64::from(role.turns) || deadline.is_some_and(|d| d <= model::now() as i64 * 1000) {
                return Err(AcceptError::Invalid("the role's budget has expired"));
            }
        }
        // What was asked in it from the phone was held to reading: a word from the desk is not.
        if !turn.is_remote() && parent.is_none() && previous.as_ref().is_some_and(|p| p.labels.iter().any(|l| l == "remote")) {
            return Err(AcceptError::Invalid("This chat was asked from your phone. Start a new chat here to go on with it."));
        }
        let link = if let Some(prior) = previous {
            let task = db.task(prior.task_id)?.ok_or(AcceptError::NoSuchTask(prior.task_id))?;
            if !self.reach_within(&prior.reach, &reach) {
                return Err(AcceptError::ReachNotWithin);
            }
            if parent.is_none() && (prior.role_version != version || prior.role != policy::role_id(meta.role.as_ref())) {
                return Err(AcceptError::Invalid("the role changed since the first turn"));
            }
            labels.extend(prior.labels);
            labels.extend(task.spec.labels);
            Some(TaskLink::Existing(prior.task_id))
        } else {
            None
        };
        if turn.is_remote() {
            labels.push("remote".into());
        }
        if turn.options.as_ref().is_some_and(|o| !o.attachments.is_empty()) {
            labels.push("untrusted:file".into());
        }
        labels.sort();
        labels.dedup();
        let model_pick = turn.options.as_ref().map(|o| o.model.clone()).filter(|m| !m.is_empty());
        let kind = if meta.recipe.is_some() { "recipe" } else if turn.is_remote() { "channel" } else { "person" };
        let saved = Envelope {
            display,
            key: key.clone(), binding, agent: meta.id.clone(), parent: meta.parent.clone(), recipe: meta.recipe.clone(),
            role: meta.role.clone(), version: version.clone(), reach: held, labels: labels.clone(),
            started, deadline, title: meta.title.clone(), text: turn.text, context: turn.context,
            asked: Some(asked.as_str().into()), origin: turn.origin, options: turn.options,
        };
        let input_ref = vault.save(&saved).map_err(|_| unavailable())?;
        let task = link.unwrap_or_else(|| TaskLink::Root(TaskSpec {
            goal_ref: input_ref.clone(),
            started_by_kind: kind.into(),
            started_by_ref: meta.recipe.as_ref().map(|r| r.id.clone()).unwrap_or_else(|| "desktop".into()),
            root_agent: meta.id.0.clone(),
            labels: labels.clone(),
            mode,
            deadline,
            budget: meta.role.as_ref().map(|r| i64::from(r.turns)),
            model_pick,
        }));
        Ok(Submission {
            scope: scope(&meta.id),
            key, task, input_ref, reach, labels,
            parent: parent.map(|p| ParentLink { run_id: p.run_id() }),
            role: policy::role_id(meta.role.as_ref()).into(),
            role_version: version,
            retries_left: 1,
        })
    }
}

impl Authority for Owner {
    fn reach_within(&self, parent: &StoredReach, child: &StoredReach) -> bool {
        policy::within(parent, child)
    }
}

impl Inputs for Owner {
    fn reopen(&self) -> Result<Arc<RunStore>, String> {
        self.open()
    }

    fn rejoin(&self, id: u64, agent: &AgentId) -> Option<(String, std::sync::mpsc::Sender<yantrik_harness::Chunk>)> {
        self.listen(id, agent)
    }
    fn fenced(&self, agent: &AgentId) {
        crate::approvals::withdraw_for_agent(&agent.0);
    }

    fn submitted(&self, id: &str) {
        self.track(id);
    }

    fn stage(&self, target: &Target, turn: Turn) -> Result<Submission, AcceptError> {
        let meta = super::store().read(|s| s.agent(&target.agent).map(|a| a.meta.clone()))
            .unwrap_or_else(|| AgentMeta::new(target.agent.clone(), target.agent.harness()));
        self.stage_for(target, turn, &meta, None, None, None)
    }

    fn resolve(&self, target: &Target, turn: &run_store::Turn, _task: &Task) -> Resolution {
        let Some((vault, db)) = self.storage() else { return Resolution::Deferred };
        let saved = match vault.read(&turn.input_ref) {
            Ok(input) => input,
            Err(e) if vault::withdrawn(&e) => return Resolution::Withdrawn,
            Err(_) => return Resolution::Deferred,
        };
        if saved.agent != target.agent || saved.key != turn.key || saved.labels != turn.labels
            || saved.version != turn.role_version || policy::role_id(saved.role.as_ref()) != turn.role
            || policy::stored(saved.reach.as_ref()) != turn.reach
        {
            return Resolution::Withdrawn;
        }
        if !saved.binding.matches(target) {
            return Resolution::Unbound;
        }
        if crate::private_mode::is_on() {
            return Resolution::Deferred;
        }
        // The person's current mode is enforced at each action by mind_mode::decide.
        if saved.deadline.is_some_and(|d| d <= (model::now() as i64) * 1000)
            || !policy::files_available(saved.options.as_ref())
        {
            return Resolution::Withdrawn;
        }
        if let Some(role) = &saved.role {
            match db.delivered_before(saved.agent.harness(), saved.agent.conversation(), turn.run_id) {
                Ok(n) if n >= u64::from(role.turns) => return Resolution::Withdrawn,
                Err(_) => return Resolution::Deferred,
                Ok(_) => {}
            }
        }
        if let Err(resolution) = policy::restore(&saved, target) {
            return resolution;
        }
        let asked = asked_in(saved.asked.as_deref()).into();
        Resolution::Ready(Box::new(Turn {
            text: saved.text, context: saved.context, origin: saved.origin, options: saved.options, asked,
        }))
    }
}

#[cfg(test)]
mod tests;
