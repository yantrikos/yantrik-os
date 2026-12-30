//! Changing an appointment: `update_event` and `update_own_event`, on the same terms as the
//! delete. What comes back is read from the store afterwards (`work::update_through`), and the
//! window goes to the day the event is on now and reads it again.

use serde_json::json;
use yantrik_app::Refused;

use super::{read_back, show_date, Fx};
use crate::answers;
use crate::backend::calls;
use crate::command::{Command, Kept, Moved, Moves, Work};
use crate::own_record::{self, Why};
use crate::take_back_key;
use yantrik_ipc_contracts::calendar::CalendarEvent;
use yantrik_ipc_transport::identity::is_agent_identity;
use crate::model::{Model, NOTHING, PART_NOTICE};
use crate::notice;
use crate::ownership;
use crate::work;

pub fn update(m: &mut Model, command: Command, fx: &mut Fx) -> Result<(), Refused> {
    match command {
        Command::Update { ask, own, caller } => {
            fx.changed(NOTHING);
            let me = if own { m.machine.who.identify(&caller) } else { None };
            let api = m.machine.api.clone();
            let record = m.machine.own.clone();
            m.writes += 1;
            fx.spawn_or(Command::WorkFailed(Work::Change), move |_| {
                let mut correcting = None;
                // Every write takes the one lock, so that none lands between the reads and the write of a correction (#2031).
                let _one = record.exclusive();
                let agent = me.as_deref().filter(|me| is_agent_identity(me)).map(str::to_string);
                let mut checked = None;
                if own {
                    // The record the service kept at creation, read back from the event's own
                    // file — so the check survives this app restarting between the create and
                    // this change, which the arena's reset can (#201).
                    let event = match calls::get(api.as_ref(), &ask.id) {
                        Ok(event) => event,
                        Err(e) => return Command::Declined(e),
                    };
                    let kept = |why: String, event: &CalendarEvent| {
                        Command::Kept(Box::new(Kept { refused: notice::Refused::Change, title: event.title.clone(), who: me.clone(), id: ask.id.clone(), why }))
                    };
                    if !ownership::may_change_unasked(event.creator.as_deref(), me.as_deref()) {
                        let why = own_change_refused(&ask.id, event.creator.as_deref(), me.as_deref());
                        return kept(why, &event);
                    }
                    // An agent's own event is corrected only while it is as that agent left it, and stays inside this
                    // calendar; a program's keeps the rule of #332 alone. A refusal here is what a stale yes meets (#2031).
                    if let Some(agent) = &agent {
                        if let Err(why) = record.may_correct(&event, agent) {
                            return kept(own_record::refused(why, &ask.id, agent), &event);
                        }
                        let Some(id) = take_back_key::fresh_id() else {
                            return kept(format!("{} could not be changed because this machine gave no randomness for its take-back. `update_event` with the same arguments changes any event, and raises a card where this desktop's mode asks for one", ask.id), &event);
                        };
                        // Read again, and the second read is the one to start from: a change that landed in between is theirs.
                        let again = match calls::get(api.as_ref(), &ask.id) {
                            Ok(again) => again,
                            Err(e) => return Command::Declined(e),
                        };
                        if own_record::stamp_of(&again) != own_record::stamp_of(&event) {
                            return kept(own_record::refused(Why::Touched, &ask.id, agent), &again);
                        }
                        correcting = Some((agent.clone(), id, event.clone()));
                        checked = Some(event);
                    }
                }
                let (result, sent) = match work::update_from(api.as_ref(), &ask, checked) {
                    Ok((stored, sent)) => (Ok(stored), Some(sent)),
                    Err(e) => (Err(e), None),
                };
                let (result, kind) = match (result, correcting) {
                    // What the store holds must be what was asked for and nothing else changed in it: else it is not stamped, which
                    // is "touched", and a correction that did not happen as asked leaves no receipt.
                    (Ok(after), Some((agent, _, before))) if !sent.as_ref().is_some_and(|sent| own_record::left_as_asked(&before, sent, &after)) => (
                        Err(format!("{} was changed by somebody else while {agent} was correcting it, so it is theirs and no receipt was kept for this change. `update_event` with the same arguments changes any event, and raises a card where this desktop's mode asks for one", ask.id)),
                        Moves::Plain,
                    ),
                    (Ok(after), Some((agent, id, before))) => {
                        let left = record.corrected(&id, &agent, &before, &after);
                        let said = own_record::said(&before, &after);
                        (Ok(after), Moves::Correction { said, id: left.id, key: left.key })
                    }
                    (result, _) => (result, Moves::Plain),
                };
                Command::Moved(Box::new(Moved { id: ask.id.clone(), result, kind }))
            });
        }
        Command::TakeBackCorrection { id, key } => {
            fx.changed(NOTHING);
            let api = m.machine.api.clone();
            let record = m.machine.own.clone();
            m.writes += 1;
            fx.spawn_or(Command::WorkFailed(Work::Change), move |_| {
                // Only what the app made a key for is read, and only while the event is exactly as the correction left it; one at a
                // time with every correction, and what is written is compared with what was meant before the step is spent.
                let _one = record.exclusive();
                let Some(event_id) = record.event_of(&id) else {
                    return Command::Declined(own_record::refused(Why::NoStep, &id, "this app"));
                };
                let current = match calls::get(api.as_ref(), &event_id) {
                    Ok(event) => event,
                    Err(_) if matches!(calls::still_there(api.as_ref(), &event_id), Ok(false)) => return Command::Gone(event_id),
                    Err(e) => return Command::Declined(e),
                };
                let earlier = match record.step_back(&id, &key, &current) {
                    Ok(earlier) => earlier,
                    Err(why) => return Command::Declined(own_record::refused(why, &event_id, "the agent")),
                };
                match calls::get(api.as_ref(), &event_id) {
                    Ok(again) if own_record::stamp_of(&again) == own_record::stamp_of(&current) => {}
                    Ok(_) => return Command::Declined(own_record::refused(Why::NotAsLeft, &event_id, "the agent")),
                    Err(e) => return Command::Declined(e),
                }
                let put_back = earlier.put_back(&event_id);
                let result = calls::update(api.as_ref(), &put_back).and_then(|_| calls::get(api.as_ref(), &event_id));
                let result = match result {
                    Ok(now) if own_record::left_as_asked(&current, &put_back, &now) => {
                        record.stepped_back(&id, &now);
                        Ok(now)
                    }
                    Ok(_) => Err(format!("{event_id} was changed by somebody else while the correction was being taken back, so it is theirs and the step stays as it was")),
                    Err(e) => Err(e),
                };
                Command::Moved(Box::new(Moved { id: event_id, result, kind: Moves::TakenBack }))
            });
        }
        Command::Moved(moved) => {
            let Moved { id, result, kind } = *moved;
            match result {
                // Answered here, in the command that carries this update's own result
                // (`answers.rs`); the window then goes to the day the event is on now.
                Ok(event) => {
                    m.notice.say("");
                    show_date(m, &event.start);
                    let mut answer = json!({
                        "id": event.id,
                        "title": event.title,
                        "start": event.start,
                        "end": event.end,
                        "all_day": event.is_all_day,
                        "notes": event.description,
                        "reminder_minutes": event.reminder_minutes,
                    });
                    // One of a series is all of it: the store keeps one event with the rule, and a change is made to every repeat.
                    if event.recurrence.is_some() {
                        answer["note"] = json!("This event repeats, so the change applies to every one of them.");
                    }
                    match kind {
                        Moves::Plain => {}
                        // The receipt of a correction: what was there and what is there, and the one press that puts it
                        // back. Its object is the correction, so each correction has a receipt of its own (#2031).
                        Moves::Correction { said, id, key } => {
                            answer["object"] = json!({ "kind": "correction", "id": id, "label": said });
                            answer["made_by"] = json!(event.creator);
                            answer["take_back"] = json!({ "action": "take_back_correction", "args": { "id": id, "key": key } });
                        }
                        // The word the shell's receipt waits for: the title the event has again.
                        Moves::TakenBack => answer["restored"] = json!(event.title),
                    }
                    answers::settle(m, fx, answer);
                }
                Err(e) => {
                    m.notice.say(format!("Could not change the event {id}: {e}"));
                    fx.settle(Err(Refused::new("not_changed", e)));
                }
            }
            fx.changed(PART_NOTICE);
            read_back(m, fx);
        }
        other => unreachable!("not a change command: {other:?}"),
    }
    Ok(())
}

/// The sentence `update_own_event` refuses with: the rule, and the door that asks a person.
fn own_change_refused(id: &str, creator: Option<&str>, me: Option<&str>) -> String {
    let who = me.unwrap_or("nobody this machine could identify");
    let why = match creator {
        Some(made_by) => format!(
            "{id} was created by {made_by} and this call is {who}: only the caller that created \
             an event may change it without a person being asked"
        ),
        None => format!(
            "{id} has no creator on record — it is older than the record, a person made it in the \
             window, or a sync stored it — and this call is {who}: only the caller that created \
             an event may change it without a person being asked"
        ),
    };
    format!("{why}. `update_event` with the same arguments changes any event, and raises a card where this desktop's mode asks for one")
}
