use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;

use sha2::{Digest, Sha256};
use yantrik_ipc_transport::{gate, peer_unit};

use super::*;

/// A process that survives the shell can rejoin. A managed adapter that
/// itself restarts must be in the same kernel account and exact service.
/// A name, PID alone, or claimed conversation conveys no authority.
#[derive(Serialize, Deserialize)]
pub(super) struct Binding {
    uid: u32,
    token_hash: String,
    session_hash: String,
    process: Option<String>,
    service: Option<String>,
}

fn process(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let start = stat.rsplit_once(')')?.1.split_whitespace().nth(19)?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    Some(token_digest(&format!("{boot}:{pid}:{start}")))
}

fn service(pid: u32) -> Option<String> {
    let text = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|line| line.strip_prefix("0::"))?;
    let unit = path.rsplit('/').next()?;
    peer_unit::HARNESS_UNITS.contains(&unit).then(|| token_digest(path))
}

impl Binding {
    pub(super) fn capture(t: &Target) -> Result<Self, AcceptError> {
        let uid = t.uid.ok_or(AcceptError::Invalid("the attached account is unknown"))?;
        Ok(Self {
            uid, token_hash: token_digest(&t.token), session_hash: token_digest(&t.session),
            process: t.pid.and_then(process), service: t.pid.and_then(service),
        })
    }

    pub(super) fn matches(&self, t: &Target) -> bool {
        if t.uid != Some(self.uid) {
            return false;
        }
        // A message can wait past a change of the agent's token: the one it was saved under still names the agent.
        let named = t.earlier.iter().chain([&t.token]).any(|token| self.token_hash == token_digest(token));
        if self.session_hash == token_digest(&t.session) {
            return named;
        }
        named
            || self.process.as_ref().is_some_and(|p| t.pid.and_then(process).as_ref() == Some(p))
            || self.service.as_ref().is_some_and(|s| t.pid.and_then(service).as_ref() == Some(s))
    }
}

pub(super) fn stored(held: Option<&Reach>) -> StoredReach {
    let (mut surfaces, ceiling) = match held {
        Some(r) => (r.surfaces.clone(), r.ceiling.clone()),
        None => (vec!["*".into()], "dangerous".into()),
    };
    surfaces.sort();
    surfaces.dedup();
    StoredReach { surfaces, ceiling }
}

/// A whole app covers its actions. An action prefix covers only prefixes
/// and exact actions below it. An unknown grade can never prove containment.
pub(super) fn within(parent: &StoredReach, child: &StoredReach) -> bool {
    if !matches!((gate::grade(&parent.ceiling), gate::grade(&child.ceiling)), (Some(a), Some(b)) if b <= a) {
        return false;
    }
    child.surfaces.iter().all(|child| parent.surfaces.iter().any(|parent| {
        let (p, c) = (parent.trim(), child.trim());
        if p == "*" {
            return true;
        }
        let (app, action) = c.split_once('.').unwrap_or((c, ""));
        match p.split_once('.') {
            None => p.eq_ignore_ascii_case(app),
            Some((name, pattern)) if name.eq_ignore_ascii_case(app) && !action.is_empty() => {
                pattern.strip_suffix('*').map_or(pattern == action, |prefix| action.starts_with(prefix))
            }
            _ => false,
        }
    }))
}

pub(super) fn role_id(role: Option<&RoleMeta>) -> &str {
    role.map_or("desktop", |role| &role.id)
}

pub(super) fn verify_role(
    meta: &AgentMeta, held: Option<&Reach>, expected: Option<&str>, remote: bool,
) -> Result<String, AcceptError> {
    if remote && (!reaches::is_held_remote(&meta.id) || held.is_none()) {
        return Err(AcceptError::Invalid("the phone hold has ended"));
    }
    match &meta.role {
        Some(saved) => {
            let catalog = Catalog::load();
            let role = catalog.find(&saved.id).ok_or(AcceptError::Invalid("the role no longer exists"))?;
            let version = role.digest();
            if role.meta() != *saved || expected.is_some_and(|v| v != version)
                || held != Some(&role.reach_for(&meta.id.0))
            {
                return Err(AcceptError::Invalid("the role or its reach changed"));
            }
            Ok(version)
        }
        None if !remote && reaches::is_held_remote(&meta.id) => {
            Err(AcceptError::Invalid("This agent is answering a message from a phone. Try again when it finishes."))
        }
        None if held.is_none() || remote => Ok("1".into()),
        None => Err(AcceptError::Invalid("the agent's reach cannot be verified")),
    }
}

pub(super) fn restore(saved: &Envelope, target: &Target) -> Result<(), Resolution> {
    let live = reaches::lookup(&target.token);
    if saved.origin.as_ref().is_some_and(|o| o.remote) {
        // Phone holds end with their listener. Never revive one at desk authority.
        if !reaches::is_held_remote(&saved.agent) || saved.reach.is_none()
            || live != saved.reach || saved.binding.token_hash != token_digest(&target.token)
        {
            return Err(Resolution::Withdrawn);
        }
    } else if let Some(meta) = &saved.role {
        let catalog = Catalog::load();
        let role = catalog.find(&meta.id).ok_or(Resolution::Withdrawn)?;
        if role.digest() != saved.version || role.meta() != *meta
            || saved.reach != Some(role.reach_for(&target.agent.0))
        {
            return Err(Resolution::Withdrawn);
        }
        if live.is_none() && saved.binding.session_hash == token_digest(&target.session) {
            return Err(Resolution::Withdrawn);
        }
        reaches::restore(&target.agent, &target.token, role).map_err(|_| Resolution::Deferred)?;
    } else if live.is_some() || saved.reach.is_some() {
        return Err(Resolution::Deferred);
    }
    if saved.binding.session_hash != token_digest(&target.session) {
        let name = saved.display.as_ref().map_or(saved.agent.harness(), |d| d.mind.as_str());
        let mut meta = AgentMeta::new(saved.agent.clone(), name);
        meta.role = saved.role.clone();
        meta.recipe = saved.recipe.clone();
        meta.parent = saved.parent.clone();
        meta.started = saved.started;
        meta.title = saved.title.clone();
        meta.conversations = saved.agent.conversation() != AgentId::MAIN;
        super::super::store().upsert_agent(meta);
    }
    Ok(())
}

pub(super) fn files_available(options: Option<&TurnOptions>) -> bool {
    let Some(opts) = options else { return true };
    opts.attachments.iter().all(|a| {
        let Ok(file) = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW).open(&a.path)
            else { return false };
        if !file.metadata().is_ok_and(|m| m.is_file() && m.len() == a.size) {
            return false;
        }
        let mut digest = Sha256::new();
        io::copy(&mut file.take(a.size.saturating_add(1)), &mut digest).is_ok_and(|n| n == a.size)
            && format!("{:x}", digest.finalize()) == a.sha256
    })
}
