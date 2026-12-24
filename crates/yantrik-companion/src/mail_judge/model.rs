//! Which model may read a mail: one at home, and no other (#1828, design 4.3 and 4.9).
//!
//! A pure function over what the shell knows of the person's AI accounts, so it is tested without the
//! shell. The shell fills [`Candidate`] from its accounts and from `runs_on::forwards_elsewhere`, the one rule
//! for a provider that sends what it is given somewhere else (`*:cloud`, `*-cloud`, LiteLLM).
//!
//! **No cloud model reads mail here, whatever the sharing choice is.** The sharing rule decides what a model
//! may be shown of what the person does; this step does not ask it, because the answer would be a model that is
//! not at home.

/// A model as the shell has it: where it is named, where it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// `<account>/<model>`, as the gateway is asked for it.
    pub name: String,
    /// The account is on this machine or the local network (`Account::local`).
    pub account_local: bool,
    /// The model sends what it is given elsewhere (`runs_on::forwards_elsewhere` found something).
    pub forwards_elsewhere: bool,
}

impl Candidate {
    fn at_home(&self) -> bool {
        self.account_local && !self.forwards_elsewhere && !self.name.trim().is_empty() && self.name.contains('/')
    }
}

/// The model that may read mail: the private lane if one is set, else the companion's picked model, and only
/// if it is at home. A lane that is set and not at home is no reason to try the next: `None`.
pub fn reader(private_lane: Option<&Candidate>, companion: Option<&Candidate>) -> Option<String> {
    private_lane.or(companion).filter(|c| c.at_home()).map(|c| c.name.clone())
}
