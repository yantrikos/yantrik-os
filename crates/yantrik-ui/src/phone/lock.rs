//! What the linked phone may ask about while the screen is locked (#2211).
//!
//! The lock refuses every mind, and a phone is asked from just then. So the person opens it, thing by
//! thing, at the unlocked desktop (Settings, "Phone"); each is shut at first and shut again by Unlink.
//! An app that is shut is not started, no door answers for it ([`reach`]), the Mind is told beforehand
//! ([`told`]), and an answer that read it all the same stays here ([`shut_read`]). Of the shell's own
//! actions two pass the lock for such a turn ([`lets`]): the mark of a recall, where the person opened
//! what they told the Mind, and the clock of another place, which says nothing of them. Files stay shut.

use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use yantrik_harness::event::Read;
use yantrik_harness::protocol::Locked;
use yantrik_ipc_transport::reach::Reach;

use super::chat::{self, Who};
use crate::agents::{reaches, AgentId};

/// What can be asked about from a phone, and what the phone is told of it while it is shut.
const THINGS: [(&str, &str); 6] = [
    ("calendar", "Your computer is locked, and your calendar is not open to the phone then. You can change that in Settings, Phone."),
    ("notes", "Your computer is locked, and your notes are not open to the phone then. You can change that in Settings, Phone."),
    ("weather", "Your computer is locked, and the weather is not open to the phone then. You can change that in Settings, Phone."),
    ("memory", "Your computer is locked, and what you told me is not open to the phone then. You can change that in Settings, Phone."),
    ("files", "Your computer is locked, and your files are not open to the phone then."),
    ("clock", "Your computer is locked, and the time in other places is not open to the phone then."),
];

/// Those that are apps: started for a question, and answering at a door of their own.
pub const APPS: [&str; 3] = ["calendar", "notes", "weather"];

/// The person's choice, kept with the link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WhileLocked {
    pub calendar: bool,
    pub notes: bool,
    pub weather: bool,
    /// What the person told the Mind: `memory_recall`.
    pub memory: bool,
}

impl WhileLocked {
    fn place(&mut self, thing: &str) -> Option<&mut bool> {
        match thing {
            "calendar" => Some(&mut self.calendar),
            "notes" => Some(&mut self.notes),
            "weather" => Some(&mut self.weather),
            "memory" => Some(&mut self.memory),
            _ => None,
        }
    }

    pub fn has(mut self, thing: &str) -> bool {
        self.place(thing).is_some_and(|open| *open)
    }

    /// The choice with `thing` turned `on` or off. `None` for what cannot be opened this way.
    pub fn with(mut self, thing: &str, on: bool) -> Option<WhileLocked> {
        *self.place(thing)? = on;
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

fn is_open(who: &Who, thing: &str) -> bool {
    opened().iter().any(|(w, open)| w == who && (thing == "clock" || open.has(thing)))
}

/// The apps `who` may ask about now.
pub fn open_apps(who: &Who, locked: bool) -> Vec<&'static str> {
    APPS.into_iter().filter(|app| !locked || is_open(who, app)).collect()
}

/// How it is now, for the Mind: nothing while the screen is not locked.
pub fn told(who: &Who, locked: bool) -> Option<Locked> {
    let (open, shut): (Vec<_>, Vec<_>) = THINGS.iter().partition(|(thing, _)| is_open(who, thing));
    locked.then(|| Locked {
        open: open.iter().map(|(thing, _)| thing.to_string()).collect(),
        shut: shut.iter().map(|(thing, say)| (thing.to_string(), say.to_string())).collect(),
    })
}

/// What one read was of, by the name the Mind tells it with.
fn thing_of(read: &Read) -> String {
    match read.name.split_once('.') {
        Some(("shell", action)) if action.starts_with("files_") => "files".into(),
        Some(("shell", "time_in")) => "clock".into(),
        Some((app, _)) => app.into(),
        None if is_memory(&read.name) => "memory".into(),
        None => crate::wire::dock::surface_for(&read.app, &crate::apps::Catalogue::shared().get()).unwrap_or_else(|| read.app.clone()),
    }
}

fn is_memory(read: &str) -> bool {
    read == "memory_recall" || yantrik_aloud::marks::ONLY_FOR_THE_VOICE.contains(&read)
}

/// What the phone is told instead of an answer for which one of `reads` is of something that is shut.
pub fn shut_read(who: &Who, locked: bool, reads: &[Read]) -> Option<&'static str> {
    let read: Vec<String> = reads.iter().map(thing_of).collect();
    THINGS.iter().find(|(thing, _)| locked && !is_open(who, thing) && read.iter().any(|r| r == thing)).map(|(_, say)| *say)
}

/// Who is linked and asked what `agent` answers in a turn that runs now.
fn asker_of(agent: &AgentId) -> Option<Who> {
    let who = chat::who_of(agent).filter(|_| reaches::is_held_remote(agent))?;
    opened().iter().any(|(w, _)| *w == who).then_some(who)
}

/// Whether the shell's own `action` passes the lock for the call being dispatched. Everything else the
/// shell can do stays refused, for a phone as for every mind.
pub fn lets(action: &str) -> bool {
    let bearer = crate::control_agent_terminal::bearer().and_then(Result::ok);
    let who = bearer.filter(|b| b.origin == yantrik_talk::Origin::Phone && !b.retired).and_then(|b| asker_of(&b.agent));
    who.is_some_and(|who| match action {
        "time_in" => is_open(&who, "clock"),
        "taint_mark" => is_open(&who, "memory"),
        _ => false,
    })
}

/// Whether the memory server may answer a recall of `agent`, whose turn is a phone's. That server is asked
/// by the Mind itself and answers under the lock too, so the switch is held here as well.
pub fn recall_is_open(agent: &AgentId, locked: bool) -> bool {
    !locked || asker_of(agent).is_some_and(|who| is_open(&who, "memory"))
}

/// A mark that passed the lock ([`lets`]) is the mark of a recall and no other.
pub fn only_of_memory(locked: bool, read: &str) -> Result<(), String> {
    if locked && !is_memory(read) {
        return Err(crate::control::LOCKED_REFUSAL.into());
    }
    Ok(())
}

/// What a door may do for `agent` while the screen is locked: the open apps, and only for the turn
/// of a phone that runs now. `None`: nothing, as for every other mind.
pub fn reach(agent: &AgentId) -> Option<Reach> {
    let who = asker_of(agent)?;
    let surfaces: Vec<String> = open_apps(&who, true).into_iter().map(str::to_string).collect();
    (!surfaces.is_empty()).then(|| Reach {
        agent: agent.0.clone(),
        role: "remote".into(),
        name: "phone while the computer is locked".into(),
        surfaces,
        ceiling: "standard".into(),
        asks_above: Some("standard".into()),
    })
}

/// The sentence about `thing`, for a test to look for.
#[cfg(test)]
pub fn sentence(thing: &str) -> &'static str {
    THINGS.iter().find(|(t, _)| *t == thing).unwrap().1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, app: &str) -> Read {
        Read { name: name.into(), app: app.into() }
    }

    #[test]
    fn each_thing_is_shut_under_the_lock_until_it_is_opened_by_itself() {
        let who = ("t-lock".to_string(), "42".to_string());
        assert_eq!(open_apps(&who, false), APPS, "an unlocked screen shuts nothing");
        assert!(told(&who, false).is_none());
        let shut = |who: &Who| told(who, true).unwrap().shut.into_keys().collect::<Vec<_>>();
        assert_eq!(shut(&who), ["calendar", "clock", "files", "memory", "notes", "weather"], "nobody is linked");
        set(&who, WhileLocked::default());
        assert!(open_apps(&who, true).is_empty());
        assert_eq!(told(&who, true).unwrap().open, ["clock"], "which says nothing of the person");
        set(&who, WhileLocked::default().with("calendar", true).unwrap());
        assert_eq!((open_apps(&who, true), told(&who, true).unwrap().open), (vec!["calendar"], vec!["calendar".to_string(), "clock".into()]));
        set(&who, WhileLocked::default().with("memory", true).unwrap());
        assert!(open_apps(&who, true).is_empty(), "it is no app");
        assert_eq!(shut(&who), ["calendar", "files", "notes", "weather"]);
        assert!(open_apps(&("t-lock".into(), "43".into()), true).is_empty(), "nobody else's");
        forget(&who);
        assert_eq!(shut(&who).len(), 6);
        for not in ["email", "shell", "terminal", "files", "clock", ""] {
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
        assert_eq!(shut_read(&who, true, &notes), Some(sentence("notes")));
        assert_eq!(shut_read(&who, false, &notes), None);
        for (name, app, thing) in [
            ("os_describe", "weather", "weather"),
            ("memory_recall", "", "memory"),
            ("memory_recall_unsure", "", "memory"),
            ("shell.files_look", "", "files"),
        ] {
            assert_eq!(shut_read(&who, true, &[read(name, app)]), Some(sentence(thing)), "{name}");
        }
        assert_eq!(shut_read(&who, true, &[read("shell.time_in", "")]), None);
        forget(&who);
        assert_eq!(shut_read(&who, true, &calendar), Some(sentence("calendar")));
        assert_eq!(shut_read(&who, true, &[read("shell.time_in", "")]), Some(sentence("clock")));
    }

    #[test]
    fn a_record_without_the_choice_opens_nothing() {
        assert_eq!(serde_json::from_str::<WhileLocked>("{}").unwrap(), WhileLocked::default());
    }

    #[test]
    fn under_the_lock_only_the_marks_of_a_recall_are_taken() {
        for name in ["memory_recall", "memory_recall_unsure", "memory_recall_not_plain"] {
            assert!(only_of_memory(true, name).is_ok(), "{name}");
        }
        for name in ["email.search", "memory_remember", "os_describe", ""] {
            assert!(only_of_memory(true, name).is_err() && only_of_memory(false, name).is_ok(), "{name}");
        }
    }
}
