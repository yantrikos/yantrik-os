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
//! Every write of the app takes one lock ([`OwnRecord::exclusive`]); a correction and a take-back hold it while they read the event, check the stamp, read it
//! again and write, and the result is compared with what was asked for before it gets its new stamp. What the person changes
//! in between is theirs: the change is refused, or the event is left unstamped, which is "touched".
//!
//! Kept in the app's own folder (`own-record.json`, `0600`, written to a new file and renamed) so it survives the app restarting;
//! without a folder (a test) it lives for the record's own lifetime. What belongs to an event that is gone is dropped, and a step
//! keeps the fields its correction changed and nothing else.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use yantrik_ipc_contracts::calendar::{CalendarEvent, UpdateEventParams};
use crate::events::CalEvent;

use crate::ownership;

/// The most events and steps kept; the oldest go first.
const KEPT: usize = 500;

/// The most events `describe` says anything about.
const PUBLISHED: usize = 8;

/// What a correction put away: the fields it changed, as they were, and no more of the event than that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    pub title: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub notes: Option<String>,
    pub reminder_minutes: Option<u32>,
    /// Whether it was an all-day event, when the correction changed that (a `time` makes a day a timed event).
    #[serde(default)]
    pub all_day: Option<bool>,
}

impl Earlier {
    /// What `before` had in each field that `after` has otherwise.
    fn of(before: &CalendarEvent, after: &CalendarEvent) -> Earlier {
        fn changed<T: Clone + PartialEq>(before: &T, after: &T) -> Option<T> {
            (before != after).then(|| before.clone())
        }
        Earlier {
            title: changed(&before.title, &after.title),
            start: changed(&before.start, &after.start),
            end: changed(&before.end, &after.end),
            notes: changed(&before.description, &after.description),
            // Putting a day back takes the lead along: the store takes an event to all-day only when the lead is said too.
            reminder_minutes: changed(&before.reminder_minutes, &after.reminder_minutes).or((before.is_all_day != after.is_all_day).then_some(before.reminder_minutes)),
            all_day: changed(&before.is_all_day, &after.is_all_day),
        }
    }

    /// The write that puts these values back.
    pub fn put_back(self, id: &str) -> UpdateEventParams {
        UpdateEventParams { id: id.to_string(), title: self.title, start: self.start, end: self.end, description: self.notes, reminder_minutes: self.reminder_minutes, is_all_day: self.all_day, ..Default::default() }
    }
}

/// The event as it must be once `sent` has been written to `checked`: the fields the write carries are the write's, every other field is
/// as it was checked.
fn applied(checked: &CalendarEvent, sent: &UpdateEventParams) -> CalendarEvent {
    let mut want = checked.clone();
    if let Some(title) = &sent.title {
        want.title = title.clone();
    }
    if let Some(start) = &sent.start {
        want.start = start.clone();
    }
    if let Some(end) = &sent.end {
        want.end = end.clone();
    }
    if let Some(notes) = &sent.description {
        want.description = notes.clone();
    }
    if let Some(minutes) = sent.reminder_minutes {
        want.reminder_minutes = minutes;
    }
    if let Some(all_day) = sent.is_all_day {
        want.is_all_day = all_day;
    }
    want
}

/// Whether `stored`, read back after `sent` was written to `checked`, is that event and nothing else: whatever somebody else changed
/// in between, in any field, shows. A field the write carries is the write's, so a change of theirs in it is overwritten and cannot
/// be told apart.
pub fn left_as_asked(checked: &CalendarEvent, sent: &UpdateEventParams, stored: &CalendarEvent) -> bool {
    stamp_of(&applied(checked, sent)) == stamp_of(stored)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    id: String,
    maker: String,
    stamp: String,
    /// Whether it stayed inside this calendar as it was left (no remote copy, nobody invited, not a series). An older record says no.
    #[serde(default)]
    inside: bool,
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

/// The corrections of one event that need nobody; the next one asks. A mind in a loop would push the first step, and with it what
/// the person had seen, out of the record.
const UNASKED: usize = 10;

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

/// Whether a change to `event` stays inside this calendar: no remote copy, nobody invited, not a series.
pub fn is_inside(event: &CalendarEvent) -> bool {
    event.remote_id.is_none() && event.attendees.is_empty() && event.recurrence.is_none()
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
    /// One correction or take-back at a time, from its first read to its stamp.
    job: Mutex<()>,
}

impl OwnRecord {
    /// A record that lives only as long as it does.
    pub fn in_memory() -> OwnRecord {
        OwnRecord { data: Mutex::new(Data::default()), file: None, job: Mutex::new(()) }
    }

    /// The record kept in `dir`, read if it is there. A file that cannot be read is no record: nothing is then made-here.
    #[cfg_attr(test, allow(dead_code))]
    pub fn kept_in(dir: &Path) -> OwnRecord {
        let file = dir.join("own-record.json");
        let data = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        OwnRecord { data: Mutex::new(data), file: Some(file), job: Mutex::new(()) }
    }

    fn data(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Held from the first read of a correction or a take-back to its stamp, so that two of them, or one and the other, never
    /// read the same event as the one to start from.
    pub fn exclusive(&self) -> std::sync::MutexGuard<'_, ()> {
        self.job.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a job holds the lock now: for the tests that every write takes it.
    #[cfg(test)]
    pub fn is_held(&self) -> bool {
        self.job.try_lock().is_err()
    }

    /// Written whole to a new file and renamed over the old, `0600`: a restart reads the one record or the other.
    fn save(&self, data: &Data) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let Some(file) = &self.file else { return };
        let temp = file.with_extension("json.new");
        let written = file.parent().is_none_or(|d| std::fs::create_dir_all(d).is_ok())
            && std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temp).and_then(|mut f| f.write_all(serde_json::to_string(data).unwrap_or_default().as_bytes()).and_then(|()| f.sync_all())).is_ok()
            && std::fs::rename(&temp, file).is_ok();
        if !written {
            let _ = std::fs::remove_file(&temp);
            tracing::warn!("the record of what an agent made could not be kept; after a restart nothing counts as made here");
        }
    }

    /// An agent made `event`, as the store kept it.
    pub fn made(&self, maker: &str, event: &CalendarEvent) {
        let mut data = self.data();
        data.made.retain(|m| m.id != event.id);
        data.made.push(Made { id: event.id.clone(), maker: maker.to_string(), stamp: stamp_of(event), inside: is_inside(event) });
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
        (made_here, untouched, is_inside(event))
    }

    /// How the latest events an agent made stand, for `describe` (`own_events`), from the events the app already holds: it asks the
    /// service for nothing. What it does not hold (outside the range in hand, or an older record) is left out, and so is one that
    /// was corrected [`UNASKED`] times, and the shell then asks as for anything unknown. The shell weighs this against the agent it verified; the app checks again, against the store,
    /// when it is asked to change one.
    pub fn published(&self, held: &[CalEvent]) -> Vec<serde_json::Value> {
        let data = self.data();
        data.made
            .iter()
            .rev()
            .take(PUBLISHED)
            .filter(|made| data.steps.iter().filter(|s| s.event == made.id).count() < UNASKED)
            .filter_map(|made| {
                let event = held.iter().find(|e| e.id == made.id)?;
                let made_here = ownership::may_change_unasked(event.creator.as_deref(), Some(&made.maker));
                made_here.then(|| serde_json::json!({ "id": made.id, "maker": made.maker, "untouched": made.stamp == event.stamp, "inside": made.inside }))
            })
            .collect()
    }

    /// `before` became `after` by a correction of `maker`'s: the step to take back, and the event as left.
    pub fn corrected(&self, id: &str, maker: &str, before: &CalendarEvent, after: &CalendarEvent) -> Left {
        let mut data = self.data();
        let key = crate::take_back_key::mint(id);
        data.steps.push(Step { id: id.to_string(), event: after.id.clone(), before: Earlier::of(before, after), after: stamp_of(after) });
        let over = data.steps.len().saturating_sub(KEPT);
        data.steps.drain(..over);
        if let Some(made) = data.made.iter_mut().find(|m| m.id == after.id) {
            made.maker = maker.to_string();
            made.stamp = stamp_of(after);
            made.inside = is_inside(after);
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

    /// Whether the record holds anything of event `id`.
    #[cfg(test)]
    pub fn holds(&self, id: &str) -> bool {
        let data = self.data();
        data.made.iter().any(|m| m.id == id) || data.steps.iter().any(|s| s.event == id)
    }

    /// The event `id` is gone: what the record holds of it, and of its steps, goes too.
    pub fn forget(&self, id: &str) {
        let mut data = self.data();
        let held = data.made.len() + data.steps.len();
        data.made.retain(|m| m.id != id);
        data.steps.retain(|s| s.event != id);
        if data.made.len() + data.steps.len() != held {
            self.save(&data);
        }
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
            made.inside = is_inside(now);
        }
        self.save(&data);
    }
}

/// The most characters of the sentence a receipt shows: what the shell keeps of one (`receipts::FIELD_MAX` is 200).
const SAID_MAX: usize = 190;

/// A text of somebody else's as a receipt quotes it: one line, its own quote marks made plain so it cannot close the quote it is in,
/// cut to `most` characters.
fn quoted(text: &str, most: usize) -> String {
    let plain: String = text.chars().map(|c| if matches!(c, '“' | '”') { '"' } else if c.is_control() { ' ' } else { c }).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.chars().count() <= most { format!("“{plain}”") } else { format!("“{}…”", plain.chars().take(most).collect::<String>().trim_end()) }
}

/// "Moved from 15:00 to 16:30 — “Dentist”": what a correction did, in the words the receipt shows. What the person's own words were
/// (the title, the notes that stood there) is quoted and shortened, and the title comes last, so that no title can tell another story.
pub fn said(before: &CalendarEvent, after: &CalendarEvent) -> String {
    fn clock(start: &str) -> &str {
        start.get(11..16).unwrap_or(start)
    }
    fn day(start: &str) -> &str {
        start.get(..10).unwrap_or(start)
    }
    fn when(start: &str, other: &str, all_day: bool) -> String {
        let at = if all_day { "all day" } else { clock(start) };
        if day(start) == day(other) { at.to_string() } else { format!("{} {at}", day(start)) }
    }
    fn minutes(event: &CalendarEvent) -> Option<i64> {
        let parse = |t: &str| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").ok();
        Some((parse(&event.end)? - parse(&event.start)?).num_minutes())
    }
    let sentence = |detail: bool, title: usize| {
        let mut parts = Vec::new();
        if before.title != after.title {
            parts.push(if detail { format!("renamed from {}", quoted(&before.title, 24)) } else { "renamed".to_string() });
        }
        if before.start != after.start {
            parts.push(format!("moved from {} to {}", when(&before.start, &after.start, before.is_all_day), when(&after.start, &before.start, after.is_all_day)));
        }
        if let (Some(was), Some(now)) = (minutes(before), minutes(after)) {
            if was != now {
                parts.push(if detail { format!("made {now} minutes long instead of {was}") } else { format!("now {now} minutes long") });
            }
        }
        if before.description != after.description {
            // What stands there now is always said: a page the mind read may be where it comes from.
            let (was, now) = (quoted(&before.description, 24), quoted(&after.description, 24));
            parts.push(match (before.description.trim().is_empty(), after.description.trim().is_empty()) {
                (true, true) => "changed the notes, which stay empty".to_string(),
                (_, true) if detail => format!("emptied the notes, which said {was}"),
                (_, true) => "emptied the notes".to_string(),
                (true, false) => format!("wrote the notes {now}"),
                (false, false) if detail => format!("changed the notes from {was} to {now}"),
                (false, false) => format!("changed the notes to {now}"),
            });
        }
        if before.reminder_minutes != after.reminder_minutes {
            let (was, now) = (before.reminder_minutes, after.reminder_minutes);
            parts.push(if detail { format!("changed the reminder from {was} to {now} minutes") } else { format!("reminder now {now} minutes") });
        }
        let what = if parts.is_empty() { "changed".to_string() } else { parts.join("; ") };
        let mut what = what.chars();
        let first: String = what.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
        format!("{first}{} — {}", what.as_str(), quoted(&after.title, title))
    };
    let full = sentence(true, 36);
    if full.chars().count() <= SAID_MAX { full } else { sentence(false, 20) }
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
    format!("{what}, so it was not changed this way. `update_event` with the same arguments changes any event, and raises a card where this desktop's mode asks for one")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "agent mind:7";

    /// After ten corrections the event is not published as the agent's own any more, so the eleventh asks; taking one back frees it.
    #[test]
    fn an_event_corrected_ten_times_asks_the_next_time() {
        let (record, mut now) = made();
        let as_held = |e: &CalendarEvent| crate::events::from_store(std::slice::from_ref(e)).remove(0);
        for n in 0..UNASKED {
            assert_eq!(record.published(&[as_held(&now)]).len(), 1, "correction {n} needs nobody");
            let mut next = now.clone();
            next.title = format!("Dentist {n}");
            record.corrected(&format!("c-{n}"), ME, &now, &next);
            now = next;
        }
        assert!(record.published(&[as_held(&now)]).is_empty(), "the next one asks");
        record.stepped_back("c-9", &now);
        assert_eq!(record.published(&[as_held(&now)]).len(), 1);
    }

    /// Words from a web page would end up in the notes: the receipt shows what stands there now, also when it has to be short.
    #[test]
    fn the_receipt_shows_the_new_notes() {
        let mut before = event("1", "Dentist", "2026-12-28T15:00:00", "2026-12-28T16:00:00");
        before.description = "Bring the X-rays".into();
        let mut after = before.clone();
        after.description = "Call 555 0100 first".into();
        assert_eq!(said(&before, &after), "Changed the notes from “Bring the X-rays” to “Call 555 0100 first” — “Dentist”");
        before.description.clear();
        assert_eq!(said(&before, &after), "Wrote the notes “Call 555 0100 first” — “Dentist”");
        let emptied = CalendarEvent { description: String::new(), ..after.clone() };
        assert_eq!(said(&after, &emptied), "Emptied the notes, which said “Call 555 0100 first” — “Dentist”");
        // Everything at once, each as long as it may be: still said, and never over the limit.
        let long = "W".repeat(200);
        let was = CalendarEvent { title: long.clone(), description: long.clone(), reminder_minutes: 1000, ..before.clone() };
        let now = CalendarEvent {
            title: "M".repeat(200), description: "Call 555 0100 first, not the old number".into(), start: "2027-01-02T09:30:00".into(),
            end: "2027-01-04T09:30:00".into(), reminder_minutes: 2000, ..before
        };
        let line = said(&was, &now);
        assert!(line.contains("“Call 555 0100") && line.chars().count() <= SAID_MAX, "{} {line}", line.chars().count());
    }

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
        assert_eq!((undone.title.as_deref(), undone.start.as_deref(), undone.end.as_deref()), (Some("Dentist"), None, Some("2026-09-30T17:30:00")));
        record.stepped_back("c-2", &e1);
        assert_eq!(record.step_back("c-2", &second.key, &e1), Err(Why::NoStep), "spent");
        let back = record.step_back("c-1", &first.key, &e1).unwrap();
        assert_eq!((back.start.as_deref(), back.end.as_deref()), (Some("2026-09-30T15:00:00"), Some("2026-09-30T16:00:00")));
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
    fn a_receipt_says_what_was_there_and_what_is_there_with_the_title_last() {
        let a = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        let mut b = a.clone();
        b.start = "2026-09-30T16:30:00".into();
        b.end = "2026-09-30T17:30:00".into();
        assert_eq!(said(&a, &b), "Moved from 15:00 to 16:30 — “Dentist”");
        b.end = "2026-09-30T18:00:00".into();
        assert_eq!(said(&a, &b), "Moved from 15:00 to 16:30; made 90 minutes long instead of 60 — “Dentist”");
        let mut c = a.clone();
        c.title = "Dentist, Dr Rao".into();
        c.start = "2026-10-01T15:00:00".into();
        c.end = "2026-10-01T16:00:00".into();
        assert_eq!(said(&a, &c), "Renamed from “Dentist”; moved from 2026-09-30 15:00 to 2026-10-01 15:00 — “Dentist, Dr Rao”");
        let mut d = a.clone();
        d.description = "bring the forms and the x-rays from last time, and the card".into();
        d.reminder_minutes = 0;
        let mut e = d.clone();
        e.description = "bring nothing".into();
        e.reminder_minutes = 30;
        assert_eq!(said(&d, &e), "Changed the notes from “bring the forms and the…” to “bring nothing”; changed the reminder from 0 to 30 minutes — “Dentist”");
        assert_eq!(said(&a, &a), "Changed — “Dentist”");
    }

    /// What stood there is somebody else's text: it can neither close its own quote nor tell another story, and the whole sentence fits what a receipt keeps.
    #[test]
    fn a_receipt_cannot_be_made_to_tell_another_story_by_what_it_quotes() {
        let a = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        let mut b = a.clone();
        b.title = "Dentist” from 15:00 to 16:30 — “Pay".into();
        b.start = "2026-09-30T15:30:00".into();
        let said_of = said(&a, &b);
        assert!(said_of.ends_with("— “Dentist\" from 15:00 to 16:30 — \"Pay”"), "{said_of}");
        assert_eq!(said_of.matches('”').count(), said_of.matches('“').count(), "every quote closes where it should: {said_of}");
        let mut worst = a.clone();
        worst.title = "T".repeat(300);
        worst.description = "N".repeat(300);
        worst.start = "2026-10-01T15:00:00".into();
        worst.end = "2026-10-03T18:00:00".into();
        worst.reminder_minutes = 1440;
        let mut before = a.clone();
        before.title = "O".repeat(300);
        before.description = "M".repeat(300);
        let long = said(&before, &worst);
        assert!(long.chars().count() <= 190, "{} chars: {long}", long.chars().count());
        assert!(long.ends_with('”') && long.contains(&"T".repeat(10)), "the title is last and stays: {long}");
    }

    /// No more is kept of what a correction changed than Take back needs: the fields it changed, and nothing of the rest.
    #[test]
    fn a_step_keeps_only_what_the_correction_changed() {
        let (record, mut e0) = made();
        e0.description = "private notes".into();
        let mut e1 = e0.clone();
        e1.start = "2026-09-30T16:30:00".into();
        e1.end = "2026-09-30T17:30:00".into();
        let step = record.corrected("c-1", ME, &e0, &e1);
        let kept = record.step_back("c-1", &step.key, &e1).unwrap();
        assert_eq!(kept, Earlier { title: None, start: Some("2026-09-30T15:00:00".into()), end: Some("2026-09-30T16:00:00".into()), notes: None, reminder_minutes: None, all_day: None });
        let (record, e0) = made();
        let mut e1 = e0.clone();
        e1.title = "Dentist, Dr Rao".into();
        let step = record.corrected("c-1", ME, &e0, &e1);
        assert_eq!(record.step_back("c-1", &step.key, &e1).unwrap(), Earlier { title: Some("Dentist".into()), ..Earlier::default() });
    }

    /// What belongs to an event that is gone is dropped, the event's steps with it.
    #[test]
    fn what_belongs_to_a_gone_event_is_dropped() {
        let (record, e0) = made();
        let mut e1 = e0.clone();
        e1.title = "Dentist!".into();
        let step = record.corrected("c-1", ME, &e0, &e1);
        record.made(ME, &event("ev-2", "Other", "2026-09-30T15:00:00", "2026-09-30T16:00:00"));
        record.forget("ev-1");
        assert_eq!(record.may_correct(&e1, ME), Err(Why::NotMadeHere));
        assert_eq!(record.event_of("c-1"), None);
        assert_eq!(record.step_back("c-1", &step.key, &e1), Err(Why::NoStep));
        assert_eq!(record.may_correct(&event("ev-2", "Other", "2026-09-30T15:00:00", "2026-09-30T16:00:00"), ME), Ok(()), "another event is kept");
    }

    /// The new record is written whole to a new file and renamed over the old, so a restart reads the one or the other.
    #[test]
    fn the_record_is_written_to_a_new_file_and_renamed() {
        let dir = std::env::temp_dir().join(format!("yantrik-calendar-own-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let e = event("ev-1", "Dentist", "2026-09-30T15:00:00", "2026-09-30T16:00:00");
        let record = OwnRecord::kept_in(&dir);
        record.made(ME, &e);
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, vec!["own-record.json".to_string()], "nothing left beside it");
        // A file that is in the way of the new one does not lose the old record.
        std::fs::create_dir(dir.join("own-record.json.new")).unwrap();
        record.made(ME, &event("ev-2", "Other", "2026-09-30T15:00:00", "2026-09-30T16:00:00"));
        assert_eq!(OwnRecord::kept_in(&dir).may_correct(&e, ME), Ok(()), "the old record still reads");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refusal_names_the_door_that_asks() {
        for why in [Why::NotMadeHere, Why::Touched, Why::Outside, Why::NotAsLeft, Why::NoStep] {
            assert!(refused(why, "ev-1", ME).contains("`update_event`"), "{why:?}");
        }
    }
}
