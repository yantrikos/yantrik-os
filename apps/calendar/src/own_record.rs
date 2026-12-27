//! What an agent made in this chat, and what it may correct of it without a card (#2031).
//!
//! The calendar service keeps who created an event (`creator`, `ownership`) and nothing about what happened to it
//! afterwards. A mind that corrects what it just made ("sorry, 16:30") may do so with no card only while the event is
//! still exactly as the mind left it: nobody else has touched it, and it reaches nothing outside this calendar. So
//! this app keeps, for each event an agent made through it, a stamp of the event as that agent last left it. A stamp
//! is a SHA-256 over the stored event, so a change by the person, by a sync or by another program moves it, whoever
//! made the change and whatever field it was.
//!
//! Three facts are read here, all from the machine's own record and never from a request: it was made by this very
//! agent (the creator the store kept AND the maker this record kept, compared to the agent the call was verified to
//! be), nobody has changed it since (the stamp), and a change stays inside it (no remote copy, nobody invited, not a
//! series). Anything unknown is a refusal that names `update_event`, which asks a person.
//!
//! A correction leaves a step: the values before and the stamp after. Taking it back puts the values back, only while
//! the event still has the stamp the correction left, so two corrections in a row are undone latest first and a later
//! edit by the person makes both refuse.
//!
//! Kept in the app's own folder (`own-record.json`, `0600`) so it survives the app restarting; without a folder (a test)
//! it lives for the record's own lifetime.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use yantrik_ipc_contracts::calendar::CalendarEvent;

use crate::ownership;

/// The most events and steps kept; the oldest go first.
const KEPT: usize = 500;

/// The most events `describe` says anything about.
const PUBLISHED: usize = 8;

/// What a correction may put back: the fields `update_own_event` can change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    pub title: String,
    pub start: String,
    pub end: String,
    pub notes: String,
    pub reminder_minutes: u32,
}

impl Earlier {
    fn of(event: &CalendarEvent) -> Earlier {
        Earlier { title: event.title.clone(), start: event.start.clone(), end: event.end.clone(), notes: event.description.clone(), reminder_minutes: event.reminder_minutes }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    id: String,
    maker: String,
    stamp: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Step {
    id: String,
    event: String,
    before: Earlier,
    after: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    made: Vec<Made>,
    steps: Vec<Step>,
}

/// Why a change is not one the mind may make unasked, or a take-back does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Not made by this agent in this chat, or not recorded as made at all (an older event, the person's own).
    NotMadeHere,
    /// Changed since it was left by the agent that made it.
    Touched,
    /// A change would reach beyond this calendar: a remote copy, other people, a series.
    Outside,
    /// A take-back for an event that no longer is as the correction left it.
    NotAsLeft,
    /// A take-back this app has no step for.
    NoStep,
}

/// The stamp of an event: everything the store holds of it.
pub fn stamp_of(event: &CalendarEvent) -> String {
    let text = serde_json::to_string(event).unwrap_or_default();
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a correction left, for the answer: its id and the key that opens its take-back.
pub struct Left {
    pub id: String,
    pub key: String,
}

pub struct OwnRecord {
    data: Mutex<Data>,
    file: Option<PathBuf>,
}

impl OwnRecord {
    /// A record that lives only as long as it does.
    pub fn in_memory() -> OwnRecord {
        OwnRecord { data: Mutex::new(Data::default()), file: None }
    }

    /// The record kept in `dir`, read if it is there. A file that cannot be read is no record: nothing is then made-here.
    #[cfg_attr(test, allow(dead_code))]
    pub fn kept_in(dir: &Path) -> OwnRecord {
        let file = dir.join("own-record.json");
        let data = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        OwnRecord { data: Mutex::new(data), file: Some(file) }
    }

    fn data(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, data: &Data) {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let Some(file) = &self.file else { return };
        let written = file.parent().is_none_or(|d| std::fs::create_dir_all(d).is_ok())
            && std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(file).and_then(|mut f| f.write_all(serde_json::to_string(data).unwrap_or_default().as_bytes())).is_ok()
            && std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)).is_ok();
        if !written {
            tracing::warn!("the record of what an agent made could not be kept; after a restart nothing counts as made here");
        }
    }

    /// An agent made `event`, as the store kept it.
    pub fn made(&self, maker: &str, event: &CalendarEvent) {
        let mut data = self.data();
        data.made.retain(|m| m.id != event.id);
        data.made.push(Made { id: event.id.clone(), maker: maker.to_string(), stamp: stamp_of(event) });
        let over = data.made.len().saturating_sub(KEPT);
        data.made.drain(..over);
        self.save(&data);
    }

    /// May `me` change `event` without a person being asked, as far as this app can tell: made here, untouched since, and
    /// staying inside this calendar.
    pub fn may_correct(&self, event: &CalendarEvent, me: &str) -> Result<(), Why> {
        let (made_here, untouched, inside) = self.facts(event, me);
        match (made_here, inside, untouched) {
            (false, _, _) => Err(Why::NotMadeHere),
            (_, false, _) => Err(Why::Outside),
            (_, _, false) => Err(Why::Touched),
            _ => Ok(()),
        }
    }

    /// The three facts about `event` for `me`, each on its own: made here, untouched since, and inside this calendar.
    fn facts(&self, event: &CalendarEvent, me: &str) -> (bool, bool, bool) {
        let data = self.data();
        let made = data.made.iter().find(|m| m.id == event.id && m.maker == me);
        let made_here = ownership::may_change_unasked(event.creator.as_deref(), Some(me)) && made.is_some();
        let untouched = made.is_some_and(|m| m.stamp == stamp_of(event));
        let inside = event.remote_id.is_none() && event.attendees.is_empty() && event.recurrence.is_none();
        (made_here, untouched, inside)
    }

    /// How the latest events an agent made stand, for `describe` (`own_events`): the shell weighs this against the agent it
    /// verified, and the app checks again when it is asked to change one. An event the store no longer has, or that has
    /// another creator than the one on record, is not listed.
    pub fn published(&self, api: &dyn crate::backend::CalendarApi) -> Vec<serde_json::Value> {
        let latest: Vec<(String, String)> = self.data().made.iter().rev().take(PUBLISHED).map(|m| (m.id.clone(), m.maker.clone())).collect();
        latest
            .into_iter()
            .filter_map(|(id, maker)| {
                let event = crate::backend::calls::get(api, &id).ok()?;
                let (made_here, untouched, inside) = self.facts(&event, &maker);
                made_here.then(|| serde_json::json!({ "id": id, "maker": maker, "untouched": untouched, "inside": inside }))
            })
            .collect()
    }

    /// `before` became `after` by a correction of `maker`'s: the step to take back, and the event as left.
    pub fn corrected(&self, id: &str, maker: &str, before: &CalendarEvent, after: &CalendarEvent) -> Left {
        let mut data = self.data();
        let key = crate::take_back_key::mint(id);
        data.steps.push(Step { id: id.to_string(), event: after.id.clone(), before: Earlier::of(before), after: stamp_of(after) });
        let over = data.steps.len().saturating_sub(KEPT);
        data.steps.drain(..over);
        if let Some(made) = data.made.iter_mut().find(|m| m.id == after.id) {
            made.maker = maker.to_string();
            made.stamp = stamp_of(after);
        }
        self.save(&data);
        Left { id: id.to_string(), key }
    }

    /// The values step `id` put away, while `current` is exactly the event it left; with the key only this app made for it.
    pub fn step_back(&self, id: &str, key: &str, current: &CalendarEvent) -> Result<Earlier, Why> {
        let data = self.data();
        let step = data.steps.iter().find(|s| s.id == id).filter(|_| crate::take_back_key::opens(id, key)).ok_or(Why::NoStep)?;
        if step.event != current.id || step.after != stamp_of(current) {
            return Err(Why::NotAsLeft);
        }
        Ok(step.before.clone())
    }

    /// The event step `id` was a correction of, if the record has the step.
    pub fn event_of(&self, id: &str) -> Option<String> {
        self.data().steps.iter().find(|s| s.id == id).map(|s| s.event.clone())
    }

    /// Step `id` was taken back and the store now holds `now`: the step is spent, and the event is as the agent left it again.
    pub fn stepped_back(&self, id: &str, now: &CalendarEvent) {
        let mut data = self.data();
        data.steps.retain(|s| s.id != id);
        if let Some(made) = data.made.iter_mut().find(|m| m.id == now.id) {
            made.stamp = stamp_of(now);
        }
        self.save(&data);
    }
}

/// "Moved “Dentist” from 15:00 to 16:30": what a correction did, in the words the receipt shows.
pub fn said(before: &CalendarEvent, after: &CalendarEvent) -> String {
    fn clock(start: &str) -> &str {
        start.get(11..16).unwrap_or(start)
    }
    fn day(start: &str) -> &str {
        start.get(..10).unwrap_or(start)
    }
    fn when(start: &str, other: &str) -> String {
        if day(start) == day(other) { clock(start).to_string() } else { format!("{} {}", day(start), clock(start)) }
    }
    fn minutes(event: &CalendarEvent) -> Option<i64> {
        let parse = |t: &str| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").ok();
        Some((parse(&event.end)? - parse(&event.start)?).num_minutes())
    }
    let mut parts = Vec::new();
    if before.title != after.title {
        parts.push(format!("Renamed “{}” to “{}”", before.title, after.title));
    }
    let name = &after.title;
    if before.start != after.start {
        parts.push(format!("Moved “{name}” from {} to {}", when(&before.start, &after.start), when(&after.start, &before.start)));
    }
    if let (Some(was), Some(now)) = (minutes(before), minutes(after)) {
        if was != now {
            parts.push(format!("Made “{name}” {now} minutes long instead of {was}"));
        }
    }
    if before.description != after.description {
        parts.push(format!("Changed the notes of “{name}”"));
    }
    if before.reminder_minutes != after.reminder_minutes {
        parts.push(format!("Changed the reminder of “{name}” from {} to {} minutes", before.reminder_minutes, after.reminder_minutes));
    }
    if parts.is_empty() { format!("Changed “{name}”") } else { parts.join("; ") }
}

/// The sentence a refused correction answers with: what is missing, and the door that asks a person.
pub fn refused(why: Why, id: &str, me: &str) -> String {
    let what = match why {
        Why::NotMadeHere => format!("{id} is not recorded as made by {me} in this chat"),
        Why::Touched => format!("{id} has been changed since {me} left it"),
        Why::Outside => format!("{id} is synced, has other people on it or repeats, so a change could reach beyond this calendar"),
        Why::NotAsLeft => format!("{id} is no longer as that correction left it"),
        Why::NoStep => format!("{id} has no correction to take back"),
    };
    format!("{what}, so it is not changed without a person being asked. Any event changes through `update_event`, which asks first")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "agent mind:7";

    fn event(id: &str, title: &str, start: &str, end: &str) -> CalendarEvent {
        CalendarEvent {
            id: id.into(), title: title.into(), description: String::new(), start: start.into(), end: end.into(), is_all_day: false, location: None,
            attendees: Vec::new(), recurrence: None, calendar_id: "default".into(), remote_id: None, creator: Some(ME.into()), reminder_minutes: 10,
        }
    }

    fn made() -> (OwnRecord, CalendarEvent) {
        let record = OwnRecord::in_memory();
        let e = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        record.made(ME, &e);
        (record, e)
    }

    /// The six conditions of #2031 that this app reads, each with that one alone missing.
    #[test]
    fn an_event_is_corrected_only_while_it_is_made_here_untouched_and_inside() {
        let (record, e) = made();
        assert_eq!(record.may_correct(&e, ME), Ok(()));
        // 2: another agent, another conversation, a program, and an event the record never saw.
        for other in ["agent mind:8", "forge.py"] {
            assert_eq!(record.may_correct(&e, other), Err(Why::NotMadeHere), "{other}");
        }
        assert_eq!(record.may_correct(&event("ev-2", "Other", "2026-09-30T15:00:00", "2026-09-30T16:00:00"), ME), Err(Why::NotMadeHere), "not in the record");
        let mut theirs = e.clone();
        theirs.creator = None;
        assert_eq!(record.may_correct(&theirs, ME), Err(Why::NotMadeHere), "no creator: the person's");
        // 3: any change by anybody else, whatever the field.
        let touches: [fn(&mut CalendarEvent); 5] = [|e| e.title = "Dentist!".into(), |e| e.start = "2026-09-30T15:30:00".into(), |e| e.description = "bring forms".into(), |e| e.reminder_minutes = 0, |e| e.location = Some("Main St".into())];
        for touch in touches {
            let mut touched = e.clone();
            touch(&mut touched);
            assert_eq!(record.may_correct(&touched, ME), Err(Why::Touched));
        }
        // 6: a remote copy, other people, a series.
        let reaches: [fn(&mut CalendarEvent); 3] = [|e| e.remote_id = Some("g-1".into()), |e| e.attendees.push(yantrik_ipc_contracts::calendar::Attendee { email: "a@b.c".into(), name: String::new(), status: yantrik_ipc_contracts::calendar::AttendeeStatus::Pending }), |e| e.recurrence = Some("FREQ=WEEKLY".into())];
        for reach in reaches {
            let mut reaching = e.clone();
            reach(&mut reaching);
            assert_eq!(record.may_correct(&reaching, ME), Err(Why::Outside));
        }
    }

    /// Two corrections in a row: each receipt undoes its own step, the latest first; a later edit by the person refuses both.
    #[test]
    fn a_step_is_taken_back_only_while_the_event_is_as_it_left_it() {
        let (record, e0) = made();
        let mut e1 = e0.clone();
        e1.start = "2026-09-30T16:30:00".into();
        e1.end = "2026-09-30T17:30:00".into();
        let first = record.corrected("c-1", ME, &e0, &e1);
        assert_eq!(record.may_correct(&e1, ME), Ok(()), "and may be corrected again");
        let mut e2 = e1.clone();
        e2.title = "Dentist (Dr Rao)".into();
        e2.end = "2026-09-30T18:00:00".into();
        let second = record.corrected("c-2", ME, &e1, &e2);
        // The first is not the latest: the event is not as it left it.
        assert_eq!(record.step_back("c-1", &first.key, &e2), Err(Why::NotAsLeft));
        let undone = record.step_back("c-2", &second.key, &e2).unwrap();
        assert_eq!((undone.title.as_str(), undone.start.as_str(), undone.end.as_str()), ("Dentist", "2026-09-30T16:30:00", "2026-09-30T17:30:00"));
        record.stepped_back("c-2", &e1);
        assert_eq!(record.step_back("c-2", &second.key, &e1), Err(Why::NoStep), "spent");
        let back = record.step_back("c-1", &first.key, &e1).unwrap();
        assert_eq!((back.start.as_str(), back.end.as_str()), ("2026-09-30T15:00:00", "2026-09-30T16:00:00"));
        // The person edits it after a correction: nothing is put back, and a key for another step opens nothing.
        let mut edited = e1.clone();
        edited.title = "Dentist, moved by me".into();
        assert_eq!(record.step_back("c-1", &first.key, &edited), Err(Why::NotAsLeft));
        assert_eq!(record.step_back("c-1", &second.key, &e1), Err(Why::NoStep), "another step's key");
        assert_eq!(record.step_back("c-1", "", &e1), Err(Why::NoStep));
        assert_eq!(record.may_correct(&edited, ME), Err(Why::Touched), "and it is theirs from now on");
    }

    #[test]
    fn the_record_survives_a_restart_privately() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("yantrik-calendar-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        OwnRecord::kept_in(&dir).made(ME, &e);
        assert_eq!(std::fs::metadata(dir.join("own-record.json")).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(OwnRecord::kept_in(&dir).may_correct(&e, ME), Ok(()));
        std::fs::write(dir.join("own-record.json"), "not json").unwrap();
        assert_eq!(OwnRecord::kept_in(&dir).may_correct(&e, ME), Err(Why::NotMadeHere), "an unreadable record is no record");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_receipt_says_what_was_there_and_what_is_there() {
        let a = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        let mut b = a.clone();
        b.start = "2026-09-30T16:30:00".into();
        b.end = "2026-09-30T17:30:00".into();
        assert_eq!(said(&a, &b), "Moved “Dentist” from 15:00 to 16:30");
        b.end = "2026-09-30T18:00:00".into();
        assert_eq!(said(&a, &b), "Moved “Dentist” from 15:00 to 16:30; Made “Dentist” 90 minutes long instead of 60");
        let mut c = a.clone();
        c.title = "Dentist, Dr Rao".into();
        c.start = "2026-10-01T15:00:00".into();
        c.end = "2026-10-01T16:00:00".into();
        assert_eq!(said(&a, &c), "Renamed “Dentist” to “Dentist, Dr Rao”; Moved “Dentist, Dr Rao” from 2026-09-30 15:00 to 2026-10-01 15:00");
        assert_eq!(said(&a, &a), "Changed “Dentist”");
    }

    #[test]
    fn a_refusal_names_the_door_that_asks() {
        for why in [Why::NotMadeHere, Why::Touched, Why::Outside, Why::NotAsLeft, Why::NoStep] {
            assert!(refused(why, "ev-1", ME).contains("`update_event`"), "{why:?}");
        }
    }
}
