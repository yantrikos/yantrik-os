//! What the linked phone may ask about while the screen is locked (#2211).
//!
//! The lock refuses every mind, and a phone is asked from just then. So the person opens it, app by
//! app, at the unlocked desktop (Settings, "Phone"); each is shut at first and shut again by Unlink.
//! An app that is shut is not started, no door answers for it ([`reach`]), the Mind is told beforehand
//! ([`shut`]), and an answer that read it all the same stays here ([`shut_read`]). The shell's own
//! actions, files and memory among them, stay refused under the lock for a phone as for every mind.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use yantrik_harness::event::Read;
use yantrik_ipc_transport::reach::Reach;

use super::chat::{self, Who};
use crate::agents::{reaches, AgentId};

/// The apps, and what the phone is told of one that is shut.
pub const APPS: [(&str, &str); 3] = [
    ("calendar", "Your computer is locked, and your calendar is not open to the phone then. You can change that in Settings, Phone."),
    ("notes", "Your computer is locked, and your notes are not open to the phone then. You can change that in Settings, Phone."),
    ("weather", "Your computer is locked, and the weather is not open to the phone then. You can change that in Settings, Phone."),
];

/// The person's choice, kept with the link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhileLocked {
    pub calendar: bool,
    pub notes: bool,
    pub weather: bool,
}

impl WhileLocked {
    fn place(&mut self, app: &str) -> Option<&mut bool> {
        match app {
            "calendar" => Some(&mut self.calendar),
            "notes" => Some(&mut self.notes),
            "weather" => Some(&mut self.weather),
            _ => None,
        }
    }

    pub fn has(mut self, app: &str) -> bool {
        self.place(app).is_some_and(|open| *open)
    }

    /// The choice with `app` turned `on` or off. `None` for an app that cannot be opened this way.
    pub fn with(mut self, app: &str, on: bool) -> Option<WhileLocked> {
        *self.place(app)? = on;
        Some(self)
    }
}

/// Who is linked, and what each opened. Whoever is not in it, a channel of the config file too, opened nothing.
fn opened() -> MutexGuard<'static, Vec<(Who, WhileLocked)>> {
    static OPENED: Mutex<Vec<(Who, WhileLocked)>> = Mutex::new(Vec::new());
    OPENED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set(who: &Who, open: WhileLocked) {
    let mut opened = opened();
    opened.retain(|(w, _)| w != who);
    opened.push((who.clone(), open));
}

pub fn forget(who: &Who) {
    opened().retain(|(w, _)| w != who);
}

fn is_open(who: &Who, app: &str) -> bool {
    opened().iter().any(|(w, open)| w == who && open.has(app))
}

/// The apps `who` may ask about now.
pub fn open(who: &Who, locked: bool) -> Vec<&'static str> {
    APPS.iter().map(|(app, _)| *app).filter(|app| !locked || is_open(who, app)).collect()
}

/// The apps `who` may not ask about now, each with what the phone is told of it.
pub fn shut(who: &Who, locked: bool) -> BTreeMap<String, String> {
    APPS.iter().filter(|(app, _)| locked && !is_open(who, app)).map(|(app, say)| (app.to_string(), say.to_string())).collect()
}

/// What the phone is told instead of an answer for which one of `reads` is of an app that is shut.
pub fn shut_read(who: &Who, locked: bool, reads: &[Read]) -> Option<&'static str> {
    let of = |read: &Read| match read.name.split_once('.') {
        Some((app, _)) => app.to_string(),
        None => crate::wire::dock::surface_for(&read.app, &crate::apps::Catalogue::shared().get()).unwrap_or_else(|| read.app.clone()),
    };
    let read: Vec<String> = reads.iter().map(of).collect();
    APPS.iter().find(|(app, _)| locked && !is_open(who, app) && read.iter().any(|r| r == app)).map(|(_, say)| *say)
}

/// What a door may do for `agent` while the screen is locked: the open apps, and only for the turn
/// of a phone that runs now. `None`: nothing, as for every other mind.
pub fn reach(agent: &AgentId) -> Option<Reach> {
    let who = chat::who_of(agent).filter(|_| reaches::is_held_remote(agent))?;
    let surfaces: Vec<String> = open(&who, true).into_iter().map(str::to_string).collect();
    (!surfaces.is_empty()).then(|| Reach {
        agent: agent.0.clone(),
        role: "remote".into(),
        name: "phone while the computer is locked".into(),
        surfaces,
        ceiling: "standard".into(),
        asks_above: Some("standard".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, app: &str) -> Read {
        Read { name: name.into(), app: app.into() }
    }

    #[test]
    fn each_app_is_shut_under_the_lock_until_it_is_opened_by_itself() {
        let who = ("t-lock".to_string(), "42".to_string());
        assert_eq!(open(&who, false), ["calendar", "notes", "weather"], "an unlocked screen shuts nothing");
        assert!(shut(&who, false).is_empty());
        set(&who, WhileLocked::default());
        assert!(open(&who, true).is_empty() && shut(&who, true).len() == 3, "off at first");
        set(&who, WhileLocked::default().with("calendar", true).unwrap());
        assert_eq!(open(&who, true), ["calendar"]);
        assert_eq!(shut(&who, true).keys().collect::<Vec<_>>(), ["notes", "weather"]);
        assert!(open(&("t-lock".into(), "43".into()), true).is_empty(), "nobody else's");
        forget(&who);
        assert!(open(&who, true).is_empty());
        for not in ["email", "shell", "terminal", ""] {
            assert!(WhileLocked::default().with(not, true).is_none(), "{not}");
        }
    }

    #[test]
    fn an_answer_that_read_what_is_shut_is_known_by_its_reads() {
        let who = ("t-lock-read".to_string(), "42".to_string());
        set(&who, WhileLocked { calendar: true, ..Default::default() });
        let calendar = [read("calendar.events_between", "")];
        let notes = [read("calendar.events_between", ""), read("notes.read_notes", "")];
        assert_eq!(shut_read(&who, true, &calendar), None);
        assert_eq!(shut_read(&who, true, &notes), Some(APPS[1].1));
        assert_eq!(shut_read(&who, true, &[read("os_describe", "weather")]), Some(APPS[2].1));
        assert_eq!(shut_read(&who, false, &notes), None);
        forget(&who);
        assert_eq!(shut_read(&who, true, &calendar), Some(APPS[0].1));
    }

    #[test]
    fn a_record_without_the_choice_opens_nothing() {
        assert_eq!(serde_json::from_str::<WhileLocked>("{}").unwrap(), WhileLocked::default());
    }
}
