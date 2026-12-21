//! Erasing content also revokes any unsent input containing it. Editing the
//! immutable submission in place would silently change the requested work.
use yantrik_harness::redact::{Prepared, Search};
use super::*;

#[derive(Default)]
pub(crate) struct Queued(Vec<(u64, Vec<Prepared>, bool)>);

fn objects(host: &Host, agent: &AgentId) -> Result<Vec<(u64, Option<Envelope>)>, String> {
    let Some((v, db)) = host.input_owner().and_then(owner).and_then(Owner::storage) else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for (id, key) in db.queued_inputs().map_err(|e| e.to_string())? {
        let Some(run) = db.run(id).map_err(|e| e.to_string())? else { continue };
        if run.harness == agent.harness() && run.conversation == agent.conversation() {
            match v.read(&key) {
                Ok(input) => found.push((id, Some(input))),
                Err(e) if vault::withdrawn(&e) => found.push((id, None)),
                Err(_) => return Err("Could not read a queued message. Check storage and try Erase again.".into()),
            }
        }
    }
    Ok(found)
}

// Match the session's free-text erasure. File names and paths are
// attachment metadata, outside the session search just like tool paths.
fn fields(input: &Envelope) -> [&str; 4] {
    [&input.text, input.context.as_deref().unwrap_or_default(), &input.title, input.display.as_ref().map_or("", |d| d.prompt.as_str())]
}

pub(crate) fn size(agent: &AgentId) -> Result<u64, String> {
    let Some(host) = crate::wire::harness::host() else { return Ok(0) };
    Ok(objects(host, agent)?.iter().filter_map(|(_, input)| input.as_ref())
        .flat_map(fields).fold(0u64, |n, s| n.saturating_add(s.len() as u64)))
}

impl Queued {
    pub(crate) fn prepare(host: Option<&Host>, agent: &AgentId) -> Result<Self, String> {
        let Some(host) = host else { return Ok(Self::default()) };
        Ok(Self(objects(host, agent)?.iter().map(|(id, input)| {
            match input {
                Some(saved) => (*id, fields(saved).into_iter().map(|s| Prepared::new(&[s])).collect(), false),
                None => (*id, Vec::new(), true),
            }
        }).collect()))
    }

    pub(crate) fn work(&self, search: &Search) -> u64 {
        self.0.iter().flat_map(|(_, texts, _)| texts).fold(0u64, |n, text| n.saturating_add(search.work(text)))
    }

    pub(crate) fn search(&mut self, search: &Search) {
        for (_, texts, hit) in &mut self.0 {
            *hit |= texts.iter().any(|text| !search.find(text).is_empty());
        }
    }

    pub(crate) fn apply(self, host: Option<&Host>) -> Result<usize, String> {
        let Some(host) = host else { return Ok(0) };
        let Some((v, db)) = host.input_owner().and_then(owner).and_then(Owner::storage) else {
            return Ok(0);
        };
        let mut count = 0;
        for (id, _, hit) in self.0 {
            if hit {
                // A retained input can outlive the flight and even its host.
                // Revoke in the store first so a replacement cannot race Erase.
                db.withdraw_leased(id).map_err(|e| e.to_string())?;
                host.cancel_run(id);
                if db.run(id).map_err(|e| e.to_string())?.is_some_and(|r| !r.state.is_final()) {
                    return Err("could not withdraw saved input".into());
                }
                count += 1;
            }
        }
        v.sweep(db).map_err(|e| e.to_string())?;
        Ok(count)
    }
}
