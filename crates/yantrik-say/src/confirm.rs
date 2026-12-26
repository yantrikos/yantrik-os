//! The line that is shown first and written on Add (#1971), as functions the shell only calls: who may press
//! Add, when the line is put away, and what Undo may delete. The shell (`crates/yantrik-ui`, `say_lane.rs`)
//! shows the line, calls these, and does the steps; it decides nothing of its own.
//!
//! **Nothing is written before the person presses Add**, and only the person presses it: [`Press::Outside`]
//! (a program, a mind, a tapped card, a queued message) is refused, the same as Undo's press today. Enter adds
//! only while the composer is empty. One line is open at a time.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::lane::Offer;
use crate::Step;

/// How long the line stays open.
pub const LIFETIME: Duration = Duration::from_secs(5 * 60);

/// How long after the line appeared Enter may add: a doubled Enter, or the one that sent the words, is not Add.
pub const ENTER_AFTER: Duration = Duration::from_millis(800);

/// What said "Add" (or "Ask the Mind instead").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// The person pressed the button on the line.
    Button,
    /// The person pressed Enter; `composer_empty` is whether the composer held nothing at that moment.
    Enter { composer_empty: bool },
    /// Anything else: a program on the socket, a mind, a tapped card, a queued message, a call to the shell's
    /// control surface.
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not the person's own press.
    NotThePerson,
    /// No line is open.
    NothingOpen,
    /// Something was put in the conversation after the line: it is gone.
    NotLast,
    /// Five minutes have passed.
    Expired,
    /// Enter with something typed is a new message, not Add.
    ComposerNotEmpty,
    /// The line open has nothing to add: it only answers a question, and its one button is "Ask the Mind instead". The line stays.
    NothingToAdd,
    /// Enter before it was let go since the line appeared, or before 800 ms had passed: not a meant press. The
    /// line stays.
    EnterTooSoon,
}

struct Open {
    row: u64,
    said: String,
    offer: Offer,
    at: Instant,
    /// When Enter was let go after the line appeared; `None` until it was.
    released: Option<Instant>,
}

/// The one line that may be open.
#[derive(Default)]
pub struct Pending(Option<Open>);

impl Pending {
    /// A line was put in the conversation at `row`. Any line open before it is put away.
    pub fn open(&mut self, row: u64, said: &str, offer: Offer, now: Instant) {
        self.0 = Some(Open { row, said: said.to_string(), offer, at: now, released: None });
    }
    /// Enter was let go (the key's release, not its press). Counts only for a line that is open at that moment, so a
    /// release from before the line appeared, or an Enter held down since, never makes the next Enter an Add.
    pub fn enter_released(&mut self, now: Instant) {
        if let Some(open) = self.0.as_mut().filter(|o| now >= o.at) {
            open.released.get_or_insert(now);
        }
    }
    pub fn is_open(&self) -> bool {
        self.0.is_some()
    }
    pub fn row(&self) -> Option<u64> {
        self.0.as_ref().map(|o| o.row)
    }
    /// Put away without writing: a new message was sent, the screen was locked, Private mode started or ended.
    pub fn close(&mut self) {
        self.0 = None;
    }
    /// Put away if it is old. `true` when a line was put away for its age.
    pub fn expire(&mut self, now: Instant) -> bool {
        let old = self.0.as_ref().is_some_and(|o| now.saturating_duration_since(o.at) >= LIFETIME);
        if old {
            self.0 = None;
        }
        old
    }

    /// The open line, if this press may use it. Refusals that say the line is gone put it away.
    fn take_if_ok(&mut self, rows: u64, now: Instant) -> Result<Open, Refused> {
        let open = self.0.as_ref().ok_or(Refused::NothingOpen)?;
        let (row, at) = (open.row, open.at);
        if now.saturating_duration_since(at) > LIFETIME {
            self.0 = None;
            return Err(Refused::Expired);
        }
        // Anything put in the conversation after the line, by anyone, puts the line away.
        if rows != row + 1 {
            self.0 = None;
            return Err(Refused::NotLast);
        }
        self.0.take().ok_or(Refused::NothingOpen)
    }

    /// Add: what is done, once, and only for the person's own press on the last line.
    pub fn add(&mut self, press: Press, rows: u64, now: Instant) -> Result<Offer, Refused> {
        match press {
            Press::Outside => return Err(Refused::NotThePerson),
            Press::Enter { composer_empty: false } => {
                return if self.is_open() { Err(Refused::ComposerNotEmpty) } else { Err(Refused::NothingOpen) };
            }
            Press::Enter { composer_empty: true } => {
                // A meant Enter: let go since the line appeared, and 800 ms after it. The line stays if it is not.
                let ready = self.0.as_ref().is_some_and(|o| o.released.is_some() && now.saturating_duration_since(o.at) >= ENTER_AFTER);
                if self.is_open() && !ready {
                    return Err(Refused::EnterTooSoon);
                }
            }
            Press::Button => {}
        }
        // A line that answered a question has no step: Add (and Enter) is not for it, and it is not used up.
        if self.0.as_ref().is_some_and(|o| o.offer.plan.steps.is_empty()) {
            return Err(Refused::NothingToAdd);
        }
        self.take_if_ok(rows, now).map(|o| o.offer)
    }

    /// "Ask the Mind instead": the person's words, to go to the mind; nothing was written. Not by Enter.
    pub fn ask_the_mind(&mut self, press: Press, rows: u64, now: Instant) -> Result<String, Refused> {
        if press != Press::Button {
            return Err(Refused::NotThePerson);
        }
        self.take_if_ok(rows, now).map(|o| o.said)
    }
}

/// The id of the event Calendar's `add_event` made, from its answer. The app answers `added` (the title), `on` and
/// `id`, and no start; `app.act` wraps that as `{ accepted, settled, result }`. What Undo compares is read back from
/// the calendar service ([`read_back`]), not taken from this answer.
pub fn made_event(step: &Step, reply: &Value) -> Option<Value> {
    if (step.app, step.action) != ("calendar", "add_event") {
        return None;
    }
    let event = reply.get("result").filter(|r| r.get("id").is_some()).unwrap_or(reply);
    let id = event.get("id")?.as_str().filter(|id| !id.is_empty())?;
    // It is the event that was asked for: the app says which title it stored.
    if event.get("added") != step.args.get("title") {
        return None;
    }
    Some(json!({ "id": id }))
}

/// What Undo keeps: the id [`made_event`] took and the event as the calendar service holds it, read back. `None` when
/// what was read is not that event.
pub fn read_back(made: &Value, stored: &Value) -> Option<Value> {
    let id = made.get("id")?.as_str()?;
    (stored.get("id").and_then(Value::as_str) == Some(id)).then(|| json!({ "id": id, "kept": kept(stored) }))
}

/// What of an event is compared before it is deleted: everything a person or a program could have changed.
fn kept(event: &Value) -> Value {
    let get = |k: &str| event.get(k).cloned().unwrap_or(Value::Null);
    let all_day = event.get("is_all_day").or_else(|| event.get("all_day")).cloned().unwrap_or(Value::Null);
    let count = |k: &str| event.get(k).and_then(Value::as_array).map_or(Value::Null, |a| json!(a.len()));
    json!({
        "title": get("title"), "description": get("description"), "start": get("start"), "end": get("end"), "all_day": all_day,
        "location": get("location"), "recurrence": get("recurrence"), "attendees": count("attendees"), "reminder_minutes": get("reminder_minutes"),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoCheck {
    /// Delete this event, and only this.
    Delete(String),
    /// It was changed since: say so and leave it.
    Changed,
    /// It is not there any more: nothing to delete.
    Gone,
}

/// The sentence for an event that is not there when Undo is pressed.
pub const ALREADY_GONE: &str = "It was already gone.";

/// Whether the calendar service said there is no such event ("No event here with id ...").
pub fn is_gone(why: &str) -> bool {
    let why = why.to_lowercase();
    why.contains("no event here with id") || why.contains("already gone") || why.contains("no event with id") || why.contains("not found")
}

/// The sentence for a delete that was left because the event was changed.
pub const CHANGED_SINCE: &str = "That event was changed since, so I left it.";

/// Whether Undo may delete: `made` is what [`made_event`] kept, `stored` the event as the calendar holds it now.
pub fn check_undo(made: &Value, stored: Option<&Value>) -> UndoCheck {
    let Some(stored) = stored else { return UndoCheck::Gone };
    let Some(id) = made.get("id").and_then(Value::as_str) else { return UndoCheck::Changed };
    if stored.get("id").and_then(Value::as_str) == Some(id) && made.get("kept") == Some(&kept(stored)) {
        UndoCheck::Delete(id.to_string())
    } else {
        UndoCheck::Changed
    }
}

#[cfg(test)]
mod tests {
    include!("confirm_tests.rs");
}
