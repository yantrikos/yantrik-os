//! Erasing content also revokes any unsent input containing it. Editing the
//! immutable submission in place would silently change the requested work.
use yantrik_harness::redact::{Prepared, Search};
use super::*;

#[derive(Default)]
pub(crate) struct Queued(Vec<(u64, Vec<Prepared>, bool)>);

fn objects(host: &Host, agent: &AgentId) -> Result<Vec<(u64, Envelope)>, String> {
    let Some(Owner { vault: Some(v), runs: Some(db) }) = host.input_owner().and_then(owner) else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for (id, key) in db.queued_inputs().map_err(|e| e.to_string())? {
        let Some(run) = db.run(id).map_err(|e| e.to_string())? else { continue };
        if run.harness == agent.harness() && run.conversation == agent.conversation() {
            match v.read(&key) {
                Ok(input) => found.push((id, input)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err("could not examine a queued input".into()),
            }
        }
    }
    Ok(found)
}

fn fields(input: &Envelope) -> [&str; 3] {
    [&input.text, input.context.as_deref().unwrap_or_default(), &input.title]
}

pub(crate) fn size(agent: &AgentId) -> u64 {
    let Some(host) = crate::wire::harness::host() else { return 0 };
    objects(host, agent).map_or(u64::MAX, |inputs| {
        inputs.iter().flat_map(|(_, input)| fields(input)).map(|s| s.len() as u64).sum()
    })
}

impl Queued {
    pub(crate) fn prepare(host: Option<&Host>, agent: &AgentId) -> Result<Self, String> {
        let Some(host) = host else { return Ok(Self::default()) };
        Ok(Self(objects(host, agent)?.iter().map(|(id, input)| {
            (*id, fields(input).into_iter().map(|s| Prepared::new(&[s])).collect(), false)
        }).collect()))
    }

    pub(crate) fn work(&self, search: &Search) -> u64 {
        self.0.iter().flat_map(|(_, texts, _)| texts).fold(0u64, |n, text| n.saturating_add(search.work(text)))
    }

    pub(crate) fn search(&mut self, search: &Search) {
        for (_, texts, hit) in &mut self.0 {
            *hit = texts.iter().any(|text| !search.find(text).is_empty());
        }
    }

    pub(crate) fn apply(self, host: Option<&Host>) -> Result<usize, String> {
        let Some(host) = host else { return Ok(0) };
        let Some(Owner { vault: Some(v), runs: Some(db) }) = host.input_owner().and_then(owner) else {
            return Ok(0);
        };
        let mut count = 0;
        for (id, _, hit) in self.0 {
            if hit {
                if !host.cancel_run(id) && db.run(id).map_err(|e| e.to_string())?
                    .is_some_and(|r| r.state == run_store::RunState::Accepted)
                {
                    return Err("could not withdraw queued input".into());
                }
                count += 1;
            }
        }
        v.sweep(db).map_err(|e| e.to_string())?;
        Ok(count)
    }
}
