//! The reader's memory does not outlive the Minds it was kept for (#1256).
//!
//! Its memory is kept per proved caller (`reader_space`): `mind:<attach key>:<pid>`,
//! `agent:<id>`, `companion`; a caller that is not proved has no memory. A key already differs
//! between two attaches, so this is defence in depth: a Mind re-attached under the same key, or a
//! pid the kernel reused, must not start in the space another process left, or it could learn
//! from the cost of a read what the other had read. So when the Minds the shell has attached
//! change, or the one answering for the companion does, the reader is ended and with it
//! everything it remembers.
//!
//! Nothing new watches for this. The shell lists its Minds every couple of seconds for the
//! picker (`wire::harness::publish`); that list passes through [`noted`] on its way, and so
//! does the one `wire::harness::choose` takes once the companion's Mind is switched, so a switch
//! through the control action or the Lens is not left to the next tick.

use std::sync::Mutex;

use yantrik_harness::Entry;

use super::reader::{self, Keeper};

/// Which Minds are attached, by id, name and process, and which answers: what a name in the memory can
/// have stood for. Not what they say about themselves (their detail line changes with the
/// model).
type Roster = Vec<(String, String, Option<u32>, bool)>;

/// The roster as the last list left it.
struct Minds {
    last: Mutex<Option<Roster>>,
}

static MINDS: Minds = Minds {
    last: Mutex::new(None),
};

impl Minds {
    /// Take note of the roster now. When it is not the one before (the first is only taken
    /// down: nothing was kept for a roster nobody had seen), `keeper` forgets.
    fn note(&self, now: &[Entry], keeper: &Keeper) {
        let mut now: Roster = now
            .iter()
            .map(|e| (e.id.clone(), e.name.clone(), e.pid, e.active))
            .collect();
        now.sort();
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.as_ref().is_some_and(|before| *before != now) {
            keeper.forget();
        }
        *last = Some(now);
    }
}

/// The Minds the shell lists, passed through: the reader forgets if they are not the ones it
/// last saw.
pub fn noted(entries: Vec<Entry>) -> Vec<Entry> {
    MINDS.note(&entries, reader::keeper());
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mind(id: &str, name: &str, active: bool) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            detail: None,
            builtin: false,
            active,
            capabilities: Default::default(),
            pid: None,
            shared: false,
            takes_turns: true,
            says_id: id.into(),
        }
    }

    fn roster(active: &str) -> Vec<Entry> {
        vec![
            mind("companion", "Yantrik Mind", active == "companion"),
            mind("hermes", "Hermes Agent", active == "hermes"),
        ]
    }

    #[test]
    fn the_reader_forgets_when_the_minds_change_and_not_when_they_do_not() {
        let (minds, keeper) = (
            Minds {
                last: Mutex::new(None),
            },
            Keeper::default(),
        );
        minds.note(&roster("companion"), &keeper);
        assert_eq!(keeper.epoch(), 0, "the first list is only taken down");
        minds.note(&roster("companion"), &keeper);
        let mut again = roster("companion");
        again[0].detail = Some("a model, said another way".into());
        again.reverse();
        minds.note(&again, &keeper);
        assert_eq!(
            keeper.epoch(),
            0,
            "the same Minds, in another order, saying another thing about themselves"
        );

        minds.note(&roster("hermes"), &keeper);
        assert_eq!(keeper.epoch(), 1, "another Mind answers for the companion");
        minds.note(&roster("hermes")[..1], &keeper);
        assert_eq!(keeper.epoch(), 2, "one is detached");
        let mut renamed = roster("hermes");
        renamed.truncate(1);
        renamed.push(mind("hermes", "Another Name", false));
        minds.note(&renamed, &keeper);
        assert_eq!(
            keeper.epoch(),
            3,
            "one attached under a name a detached one had"
        );
        let mut restarted = renamed.clone();
        restarted[0].pid = Some(4242);
        minds.note(&restarted, &keeper);
        assert_eq!(keeper.epoch(), 4, "the same id and name, in another process");
    }

    /// Choosing the companion's Mind ends what the reader kept for the old one at once, not at
    /// the next tick of the list. `choose` reaches the process-wide reader, which other tests
    /// also move, so its call is read where it stands; what it notes is run on a local one.
    #[test]
    fn choosing_a_mind_notes_the_roster_and_a_choice_changes_it() {
        let source = include_str!("../wire/harness.rs");
        let body = source.split("pub fn choose(host").nth(1).and_then(|rest| rest.split("\n}\n").next()).expect("choose");
        let noted_on_success = "host.set_active(id).map(|()| drop(crate::capture::reader_minds::noted(host.list())))";
        assert!(body.contains(noted_on_success), "the roster is noted once the choice is made, not only when it fails");

        use yantrik_harness::{protocol, Host};
        let (host, minds, keeper) = (Host::new(vec![]), Minds { last: Mutex::new(None) }, Keeper::default());
        for id in ["pi", "hermes"] {
            host.handle(protocol::ATTACH, &serde_json::json!({ "id": id, "name": id })).unwrap();
        }
        minds.note(&host.list(), &keeper);
        let other = if host.active_id() == "pi" { "hermes" } else { "pi" };
        host.set_active(other).unwrap();
        minds.note(&host.list(), &keeper);
        assert_eq!(keeper.epoch(), 1, "a choice moves the roster, so the reader forgets");
    }
}
