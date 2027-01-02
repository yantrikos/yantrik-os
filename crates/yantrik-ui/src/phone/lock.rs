//! Under the lock a linked account gets from its phone what it gets with an open screen (#2211).
//!
//! The owner's word, 1 January 2027: "apps and mind should as always on." The lock keeps out whoever
//! stands at the computer. It does not shut the person's Mind and apps to the person, who is asked for
//! by their own linked account. For every other caller it stays as it was: no door runs a call with an
//! agent's token while the screen is locked, since the shell does not say what that token may do.
//!
//! This file is the whole exception. It holds while a turn of the linked account's chat runs, for that
//! chat's token (which turns in a row may share), and it is asked at each call: Unlink, Private mode and
//! the end of the turn close it for the next one.
//! That such a turn only reads is not decided here but at the gate, as with an open screen.

use std::sync::{Mutex, MutexGuard};

use yantrik_harness::host::Bearer;
use yantrik_ipc_transport::reach::Reach;
use yantrik_talk::Origin;

use super::chat::{self, Who};
use crate::agents::{reaches, AgentId};

/// The apps a phone asks about: started for its question, and answering at doors of their own.
pub const APPS: [&str; 3] = ["calendar", "notes", "weather"];
/// Of the shell's own actions: the looks at files, the clock of a place, and the marks that say what was
/// read, without which a recall is not given out.
const SHELL: [&str; 6] = ["files_find", "files_list", "files_look", "time_in", "taint_mark", "taint_scope"];

/// The accounts that are linked in Settings. A channel of the config file is none.
fn linked() -> MutexGuard<'static, Vec<Who>> {
    static LINKED: Mutex<Vec<Who>> = Mutex::new(Vec::new());
    LINKED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn link(who: &Who) {
    unlink(who);
    linked().push(who.clone());
}

pub fn unlink(who: &Who) {
    linked().retain(|w| w != who);
}

#[cfg(test)]
pub fn is_linked(who: &Who) -> bool {
    linked().contains(who)
}

/// Whether `agent` answers a linked account in a turn that runs now.
pub fn opens(agent: &AgentId, private: bool) -> bool {
    !private && reaches::is_held_remote(agent) && chat::who_of(agent).is_some_and(|who| linked().contains(&who))
}

/// The agent whose token `bearer` is, if the lock opens for it.
fn opened(bearer: Option<Bearer>, private: bool) -> Option<AgentId> {
    bearer.filter(|b| b.origin == Origin::Phone && !b.retired).map(|b| b.agent).filter(|agent| opens(agent, private))
}

/// Whether the shell's own `action` passes the lock for a call of `bearer`.
pub fn lets(action: &str, bearer: Option<Bearer>, private: bool) -> bool {
    SHELL.contains(&action) && opened(bearer, private).is_some()
}

/// What the doors of the apps may do for `bearer` while the screen is locked.
pub fn reach(bearer: Option<Bearer>, private: bool) -> Option<Reach> {
    Some(Reach {
        agent: opened(bearer, private)?.0,
        role: "remote".into(),
        name: "phone while the computer is locked".into(),
        surfaces: APPS.map(str::to_string).into(),
        ceiling: "standard".into(),
        asks_above: Some("standard".into()),
    })
}
