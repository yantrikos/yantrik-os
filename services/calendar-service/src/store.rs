//! The event store: one JSON file per event, under `~/.local/share/yantrik/calendar/`.
//!
//! Separate from the RPC wiring in `main.rs` so the rules that decide whether a day has
//! anything on it can be tested without a socket, a service manager, or a desktop. The
//! calendar's whole job lives here.

use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use yantrik_ipc_contracts::calendar::{
    parse_stamp, CalendarEvent, CalendarGaps, CalendarRevision, CreateEventParams, EventsParams,
    UpdateEventParams, UpsertRemoteEventParams, DEFAULT_REMINDER_MINUTES, MAX_REMINDER_MINUTES,
};
use yantrik_ipc_contracts::email::ServiceError;

fn failed(message: impl Into<String>) -> ServiceError {
    ServiceError { code: -32000, message: message.into() }
}

fn bad_request(message: impl Into<String>) -> ServiceError {
    ServiceError { code: -32602, message: message.into() }
}

/// Whether `id` can name a file in this store's folder and nothing else.
///
/// Every id this service hands out is a uuid7 — lowercase hex and dashes, 36 characters — and a
/// remote calendar's id never becomes a filename (it lives inside the event file and is found by
/// scanning), so a real id is a short run of letters, digits and dashes. Anything else is not an
/// id this store ever issued: separators, `..`, a leading dot and absurd lengths all fall
/// outside that set. Every door that builds a path from an id checks it before touching the
/// filesystem, because ids arrive from callers — over a socket that checks nobody (#161) as
/// well as over one that does — and an id that is really a path is a read or a write to any
/// `.json` the person owns. The rule notes-service's `note_path` keeps (#320).
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The refusal for an id that is not one, saying what ids are so a caller that spelled a path
/// learns the store is keyed by names.
fn not_an_id(id: &str) -> ServiceError {
    bad_request(format!(
        "`{id}` is not an event id; ids are the names list_events reports, never paths"
    ))
}

/// Parse an ISO 8601 datetime. Accepts `2026-03-18T10:00:00` and bare `2026-03-18`,
/// the latter as the start of that day. The one implementation lives in the contracts crate
/// because the reminder timer reads these files too, from another service.
pub fn parse_iso_datetime(s: &str) -> Option<NaiveDateTime> {
    parse_stamp(s)
}

/// What a requested reminder lead becomes on disk: the caller's value, the default when the
/// caller did not say, and a refusal for a lead past the cap rather than a silently shortened
/// one — the caller gets told what would not fit instead of finding out later.
fn resolve_reminder(minutes: Option<u32>) -> Result<u32, ServiceError> {
    match minutes {
        Some(m) if m > MAX_REMINDER_MINUTES => Err(bad_request(format!(
            "`reminder_minutes` ({m}) is longer than the cap of {MAX_REMINDER_MINUTES}"
        ))),
        Some(m) => Ok(m),
        None => Ok(DEFAULT_REMINDER_MINUTES),
    }
}

/// A path's modification time in nanoseconds since the Unix epoch, or 0 when it has none.
///
/// Zero for anything unreadable rather than an error: this feeds [`EventStore::revision`], whose
/// whole job is to be the cheapest question on the socket, and a filesystem that will not report a
/// time is a reason to fall back to the event count, not a reason to fail.
fn modified_nanos(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// The most files of the store that are read, and the most bytes of one.
const MAX_EVENT_FILES: usize = 20_000;
const MAX_EVENT_BYTES: u64 = 1024 * 1024;

/// Files that Yantrik itself keeps beside the events, and that are no events: which entries a mind made (`own_record.rs` in Calendar) and
/// which reminders were shown (`reminders.rs` in the notifications service). By their whole names: any other `.json` that cannot be
/// read still counts as an entry that could not be read.
const NOT_EVENTS: &[&str] = &["own-record.json", ".reminded.json"];

/// The files of the store that will be read, and how many were left out.
struct Files {
    paths: Vec<PathBuf>,
    left_out: u64,
}

/// The events on disk.
pub struct EventStore {
    dir: PathBuf,
}

impl EventStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Where the events live. `describe_view` reports it, so a caller reads the directory this
    /// store actually answers from rather than assuming the default one.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn event_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// One event file, if it is a regular file of at most [`MAX_EVENT_BYTES`]. A named pipe called `x.json` blocks whoever opens
    /// it, a device never ends and a 5 MB file is no event: none of them is opened, and each counts as not read. `metadata`
    /// follows a link, so a link to a pipe or a device is refused too.
    fn read_event(&self, path: &Path) -> Option<CalendarEvent> {
        use std::io::Read;
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > MAX_EVENT_BYTES {
            return None;
        }
        // The file may have grown since it was looked at: what is read is bounded all the same.
        let mut data = String::new();
        std::fs::File::open(path).ok()?.take(MAX_EVENT_BYTES + 1).read_to_string(&mut data).ok()?;
        if data.len() as u64 > MAX_EVENT_BYTES {
            return None;
        }
        serde_json::from_str(&data).ok()
    }

    /// The `.json` files of the store, at most [`MAX_EVENT_FILES`], and how many more there were (or entries that could not be
    /// listed): those are not read, and the calendar is not whole.
    fn files(&self) -> std::io::Result<Files> {
        let mut files = Files { paths: Vec::new(), left_out: 0 };
        for entry in std::fs::read_dir(&self.dir)? {
            let Ok(entry) = entry else {
                files.left_out += 1;
                continue;
            };
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|name| NOT_EVENTS.contains(&name)) {
                continue;
            }
            if files.paths.len() < MAX_EVENT_FILES {
                files.paths.push(path);
            } else {
                files.left_out += 1;
            }
        }
        Ok(files)
    }

    fn write_event(&self, event: &CalendarEvent) -> Result<(), ServiceError> {
        // The id read back out of a file is as untrusted as one off the socket: it names the
        // path this write lands on, and `update` writes the event a file carried — so a file
        // planted with a path for its id cannot aim a later write outside the folder either.
        if !valid_id(&event.id) {
            return Err(not_an_id(&event.id));
        }
        // The directory can be missing on a machine where nothing has been saved yet, and a
        // calendar that refuses the first event anyone gives it is not a calendar.
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| failed(format!("Cannot create {}: {e}", self.dir.display())))?;
        let data = serde_json::to_string_pretty(event)
            .map_err(|e| failed(format!("Failed to serialize event: {e}")))?;
        // The store reads back no file over the limit (`read_event`): an entry that long would be said ok and then be in no list. It is
        // refused here, in words the person can use, and what was stored before is left as it was.
        if data.len() as u64 > MAX_EVENT_BYTES {
            return Err(bad_request("This entry is too long to save. Shorten its notes."));
        }
        // Temp file and rename, never a write in place: these files are a person's calendar,
        // and an in-place write interrupted by a crash or a full disk leaves half an event
        // where the whole one used to be. A rename either happens or does not, and the old
        // file stays readable up to the instant the new one takes its place.
        let path = self.event_path(&event.id);
        let temp = path.with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&temp, data)
            .map_err(|e| failed(format!("Failed to write event: {e}")))?;
        if let Err(e) = std::fs::rename(&temp, &path) {
            // A failed rename must not leave the temp file behind to be mistaken for an
            // event by anything scanning the directory.
            let _ = std::fs::remove_file(&temp);
            return Err(failed(format!("Failed to store event: {e}")));
        }
        Ok(())
    }

    /// One event by id, or `None` if nothing is stored under it.
    ///
    /// An id that is not one is also `None`, decided before the filesystem is touched: both
    /// callers that return a `Result` — the raw method and [`Self::update`] — answer a miss
    /// with -32602, so a path spelled at this door is refused without ever being opened.
    pub fn get(&self, id: &str) -> Option<CalendarEvent> {
        if !valid_id(id) {
            return None;
        }
        self.read_event(&self.event_path(id))
    }

    /// Every event on disk, in no particular order. The whole directory.
    ///
    /// Only [`Self::find_by_remote_id`] uses this, and only because a remote id is not a filename:
    /// the store is keyed by the id it gave the event, and a sync arrives holding the other one.
    /// A calendar is tens to hundreds of small files, so the scan is cheaper than a second index
    /// that could disagree with the files.
    fn all_events(&self) -> Vec<CalendarEvent> {
        let Ok(files) = self.files() else {
            return Vec::new();
        };
        files.paths.iter().filter_map(|p| self.read_event(p)).collect()
    }

    /// What a listing leaves out: files that could not be read, and events that repeat (see [`CalendarGaps`]). Over every file of
    /// the store, whatever the range. A directory that cannot be read is not counted as empty: it is unreadable as a whole.
    pub fn gaps(&self) -> Result<CalendarGaps, ServiceError> {
        let files = match self.files() {
            Ok(files) => files,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(CalendarGaps::default()),
            Err(e) => return Err(failed(format!("Cannot read calendar dir: {e}"))),
        };
        // What was left out of the reading (past the file limit) was not read.
        let mut gaps = CalendarGaps { unreadable: files.left_out, repeating: 0 };
        for path in &files.paths {
            match self.read_event(path) {
                None => gaps.unreadable += 1,
                Some(event) if event.recurrence.is_some() => gaps.repeating += 1,
                Some(_) => {}
            }
        }
        Ok(gaps)
    }

    /// What the store is at: how many events it holds, and the newest modification time under it.
    ///
    /// The question an open window asks instead of re-listing a month. It stats, it does not
    /// read: parsing every file to answer "has anything changed" would cost more than the listing
    /// it exists to avoid. The directory's own time is in the maximum because creating or removing
    /// an event touches the directory rather than any surviving file, and every file's is in it
    /// because editing one touches only that file.
    ///
    /// A missing directory is a calendar with nothing in it rather than an error, the same rule
    /// [`Self::list`] follows — and the token it answers with is the same one an empty directory
    /// gives, so the first event stored moves it.
    ///
    /// Reading never changes it. That is the property a caller polling this depends on, and the
    /// reason nothing here writes, touches or creates anything.
    pub fn revision(&self) -> CalendarRevision {
        let mut newest = modified_nanos(&self.dir);
        let mut events = 0u64;
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                events += 1;
                newest = newest.max(modified_nanos(&path));
            }
        }
        CalendarRevision { events, newest_nanos: newest }
    }

    /// The stored event carrying this remote id, if the machine has already seen it.
    pub fn find_by_remote_id(&self, remote_id: &str) -> Option<CalendarEvent> {
        self.all_events()
            .into_iter()
            .find(|e| e.remote_id.as_deref() == Some(remote_id))
    }

    /// Every event overlapping the requested range, oldest first.
    ///
    /// Overlap, not containment: an event that starts before the range and ends inside it is on
    /// those days and has to be listed, or a month view loses anything spanning its first day.
    pub fn list(&self, params: &EventsParams) -> Result<Vec<CalendarEvent>, ServiceError> {
        let range_start = parse_iso_datetime(&params.start_date)
            .ok_or_else(|| bad_request(format!("`start_date` is not a date: {}", params.start_date)))?;
        let range_end = parse_iso_datetime(&params.end_date)
            .ok_or_else(|| bad_request(format!("`end_date` is not a date: {}", params.end_date)))?;

        let files = match self.files() {
            Ok(files) => files,
            // Nothing saved yet is an empty calendar, not a broken one.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(failed(format!("Cannot read calendar dir: {e}"))),
        };

        let mut events = Vec::new();
        // What is not read here is counted by `gaps`, which the readers that say "nothing" ask.
        for path in &files.paths {
            let Some(event) = self.read_event(path) else { continue };
            let ev_start = parse_iso_datetime(&event.start);
            let ev_end = parse_iso_datetime(&event.end);
            let starts_before_range_ends = ev_start.map(|s| s <= range_end).unwrap_or(true);
            let ends_after_range_starts = ev_end.or(ev_start).map(|e| e >= range_start).unwrap_or(true);
            if starts_before_range_ends && ends_after_range_starts {
                events.push(event);
            }
        }
        events.sort_by(|a, b| a.start.cmp(&b.start));
        Ok(events)
    }

    /// Store a new event and return it as stored, with the id it was given.
    pub fn create(&self, params: &CreateEventParams) -> Result<CalendarEvent, ServiceError> {
        let title = params.title.trim();
        if title.is_empty() {
            return Err(bad_request("`title` is empty"));
        }
        let start = parse_iso_datetime(&params.start)
            .ok_or_else(|| bad_request(format!("`start` is not a date and time: {}", params.start)))?;
        let end = parse_iso_datetime(&params.end)
            .ok_or_else(|| bad_request(format!("`end` is not a date and time: {}", params.end)))?;
        if end < start {
            return Err(bad_request(format!(
                "`end` ({}) is before `start` ({})",
                params.end, params.start
            )));
        }
        let reminder_minutes = resolve_reminder(params.reminder_minutes)?;

        let event = CalendarEvent {
            id: uuid7::uuid7().to_string(),
            title: title.to_string(),
            description: params.description.clone(),
            start: params.start.clone(),
            end: params.end.clone(),
            is_all_day: params.is_all_day,
            location: params.location.clone(),
            attendees: params.attendees.clone(),
            recurrence: None,
            calendar_id: "default".to_string(),
            remote_id: None,
            // Who made this, as the creating surface verified them and nobody since can argue
            // with: the record `delete_own_event` reads back when a caller asks to take the
            // event off without anybody being asked (#201). Stored in the event's own file, so
            // it outlives the app that took the call. This service keeps what it is handed and
            // decides nothing from it — the rule sits in the surface, which is the only place
            // that knows who is asking right now.
            creator: params.creator.clone(),
            reminder_minutes,
        };
        self.write_event(&event)?;
        Ok(event)
    }

    /// Store an event that belongs to a remote calendar, once, under the id it has out there.
    ///
    /// Idempotent by `remote_id`: the first call stores it and gives it an id of ours, every call
    /// after that edits the same file. Without this, the only way in was `create`, and syncing a
    /// week twice would have left two of every event — which is the shape the companion's private
    /// SQLite cache was hiding rather than solving.
    ///
    /// The stored id is never changed, because other things may already point at it.
    pub fn upsert_remote(
        &self,
        params: &UpsertRemoteEventParams,
    ) -> Result<CalendarEvent, ServiceError> {
        if params.remote_id.trim().is_empty() {
            return Err(bad_request("`remote_id` is empty"));
        }
        let title = params.title.trim();
        if title.is_empty() {
            return Err(bad_request("`title` is empty"));
        }
        let start = parse_iso_datetime(&params.start)
            .ok_or_else(|| bad_request(format!("`start` is not a date and time: {}", params.start)))?;
        let end = parse_iso_datetime(&params.end)
            .ok_or_else(|| bad_request(format!("`end` is not a date and time: {}", params.end)))?;
        if end < start {
            return Err(bad_request(format!(
                "`end` ({}) is before `start` ({})",
                params.end, params.start
            )));
        }

        let existing = self.find_by_remote_id(&params.remote_id);
        let event = CalendarEvent {
            // Keep the id the store already gave it; only a first sight mints one.
            id: existing
                .as_ref()
                .map(|e| e.id.clone())
                .unwrap_or_else(|| uuid7::uuid7().to_string()),
            title: title.to_string(),
            description: params.description.clone(),
            start: params.start.clone(),
            end: params.end.clone(),
            is_all_day: params.is_all_day,
            location: params.location.clone(),
            attendees: params.attendees.clone(),
            recurrence: existing.as_ref().and_then(|e| e.recurrence.clone()),
            calendar_id: existing
                .as_ref()
                .map(|e| e.calendar_id.clone())
                .unwrap_or_else(|| "default".to_string()),
            remote_id: Some(params.remote_id.clone()),
            // A re-sync edits an event; it does not adopt it. An event a surface caller made
            // and later pushed out to a remote calendar keeps the creator it was stored with,
            // so a sync cannot hand somebody else's event to the syncer.
            creator: existing.as_ref().and_then(|e| e.creator.clone()),
            // Same rule as the creator: the remote calendar has no opinion about this event's
            // reminder — the wire does not even carry one — so a re-sync keeps the lead the
            // person set here instead of resetting it to the default every time Google syncs.
            reminder_minutes: existing
                .as_ref()
                .map(|e| e.reminder_minutes)
                .unwrap_or(DEFAULT_REMINDER_MINUTES),
        };
        self.write_event(&event)?;
        Ok(event)
    }

    /// Change a stored event. Fields left out keep what they had.
    pub fn update(&self, params: &UpdateEventParams) -> Result<CalendarEvent, ServiceError> {
        // Before the read this update starts from: the argument's id names the file to open,
        // and an id that is a path would open one outside the folder.
        if !valid_id(&params.id) {
            return Err(not_an_id(&params.id));
        }
        let mut event = self
            .get(&params.id)
            .ok_or_else(|| bad_request(format!("No event here with id {}", params.id)))?;

        if let Some(v) = &params.title {
            if v.trim().is_empty() {
                return Err(bad_request("`title` is empty"));
            }
            event.title = v.trim().to_string();
        }
        if let Some(v) = &params.start {
            parse_iso_datetime(v).ok_or_else(|| bad_request(format!("`start` is not a date and time: {v}")))?;
            event.start = v.clone();
        }
        if let Some(v) = &params.end {
            parse_iso_datetime(v).ok_or_else(|| bad_request(format!("`end` is not a date and time: {v}")))?;
            event.end = v.clone();
        }
        if let (Some(s), Some(e)) = (parse_iso_datetime(&event.start), parse_iso_datetime(&event.end)) {
            if e < s {
                return Err(bad_request(format!(
                    "`end` ({}) is before `start` ({})",
                    event.end, event.start
                )));
            }
        }
        if let Some(v) = &params.description {
            event.description = v.clone();
        }
        if let Some(v) = &params.location {
            event.location = Some(v.clone());
        }
        if let Some(v) = params.is_all_day {
            // The reminder must not be stopped silently (#332). The notifications service
            // announces timed events only, and every stored event carries a lead, so making a
            // timed event all-day would keep a `reminder_minutes` on file that never fires
            // again. Refused rather than applied, in a sentence that says what to do instead:
            // keep the time, or take the event off and add it again as an all-day one. The
            // other direction gains a reminder rather than losing one and stays allowed, and
            // `upsert_remote` — the sync's own door — sets the flag from the remote and is not
            // an update the caller chose.
            //
            // Said, it is not silent: a call that carries `reminder_minutes` beside `all_day`
            // knows the lead and means it to stay on file as it is. That is how a take-back puts
            // a day back after a `time` had made it a timed event (#2153).
            if v && !event.is_all_day && params.reminder_minutes.is_none() {
                return Err(bad_request(format!(
                    "`{}` is a timed event announced {} minutes before it starts, and all-day \
                     events are never announced: making it all-day would silently stop the \
                     reminder. Leave `all_day` out to keep the time, give `reminder_minutes` \
                     too to say you know the reminder stops, or delete the event and add it \
                     again as an all-day one",
                    event.title, event.reminder_minutes
                )));
            }
            event.is_all_day = v;
        }
        if let Some(v) = &params.attendees {
            event.attendees = v.clone();
        }
        // Set once, when a locally made event has just been pushed out to a remote calendar and
        // has an id there. An update that does not mention it leaves it alone, so editing a synced
        // event does not quietly orphan it from the calendar it came from — which would show up
        // on the next sync as a duplicate rather than as the edit it was.
        if let Some(v) = &params.remote_id {
            event.remote_id = Some(v.clone());
        }
        if let Some(v) = params.reminder_minutes {
            event.reminder_minutes = resolve_reminder(Some(v))?;
        }

        self.write_event(&event)?;
        Ok(event)
    }

    /// Remove an event. Removing something that was never here is an error, not a success:
    /// the caller asked for a state change that did not happen.
    pub fn delete(&self, id: &str) -> Result<(), ServiceError> {
        // The one door that removes files: an id that is a path would remove one outside the
        // folder, which is what notes-service's delete did before #320.
        if !valid_id(id) {
            return Err(not_an_id(id));
        }
        let path = self.event_path(id);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(bad_request(format!("No event here with id {id}")))
            }
            Err(e) => Err(failed(format!("Failed to delete event: {e}"))),
        }
    }
}

#[cfg(test)]
mod bounds_tests {
    //! What the store reads is bounded (#1987, round 3): regular files, 1 MB each, 20,000 of them. The rest count as not read.
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yantrik-cal-bounds-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const EVENT: &str = r#"{"id":"e","title":"Dentist","description":"","start":"2026-12-29T09:00:00","end":"2026-12-29T10:00:00","is_all_day":false,"location":null,"attendees":[],"recurrence":null,"calendar_id":"default","remote_id":null}"#;

    fn range() -> EventsParams {
        EventsParams { start_date: "2026-12-01".into(), end_date: "2026-12-31".into() }
    }

    /// Run `f` where a hang is a failure that says so, not a test run that never ends.
    fn within_five_seconds<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(Duration::from_secs(5)).expect("it hung")
    }

    /// A new account has no calendar folder yet: that is an empty, whole calendar, not one that could not be read.
    #[test]
    fn a_store_whose_folder_does_not_exist_yet_is_empty_and_whole() {
        let store = EventStore::new(std::env::temp_dir().join(format!("yantrik-cal-never-made-{}", std::process::id())));
        assert_eq!(store.list(&range()).unwrap().len(), 0);
        assert_eq!(store.gaps().unwrap(), CalendarGaps::default());
        assert_eq!(store.revision().events, 0);
    }

    #[test]
    fn a_whole_store_is_listed_and_counted_whole() {
        let d = dir("whole");
        std::fs::write(d.join("e.json"), EVENT).unwrap();
        let store = EventStore::new(d.clone());
        assert_eq!(store.list(&range()).unwrap().len(), 1);
        assert_eq!(store.gaps().unwrap(), CalendarGaps::default());
        let _ = std::fs::remove_dir_all(d);
    }

    /// Seen on a test machine: every appointment was listed, and the answer ended "Some entries could not be read.", from the first
    /// reminder on, or from the first event a mind made.
    #[test]
    fn what_yantrik_keeps_beside_the_events_is_no_event_that_could_not_be_read() {
        let d = dir("own-files");
        std::fs::write(d.join("e.json"), EVENT).unwrap();
        std::fs::write(d.join("own-record.json"), r#"{"made":[],"steps":[]}"#).unwrap();
        std::fs::write(d.join(".reminded.json"), r#"{"e":"2026-03-18T09:05:00"}"#).unwrap();
        let store = EventStore::new(d.clone());
        assert_eq!(store.list(&range()).unwrap().len(), 1);
        assert_eq!(store.gaps().unwrap(), CalendarGaps::default());
        // Any other file that cannot be read is still said.
        for name in ["broken.json", ".other.json", "own-record2.json"] {
            std::fs::write(d.join(name), "not json").unwrap();
        }
        assert_eq!(store.gaps().unwrap(), CalendarGaps { unreadable: 3, repeating: 0 });
        let _ = std::fs::remove_dir_all(d);
        // The names are the ones that their owners write.
        let owners = [include_str!("../../../apps/calendar/src/own_record.rs"), include_str!("../../notifications-service/src/reminders.rs")];
        for (name, owner) in NOT_EVENTS.iter().zip(owners) {
            assert!(owner.contains(&format!("join(\"{name}\")")), "{name}");
        }
    }

    /// A named pipe called x.json blocks whoever opens it for reading, so listing and counting hung on it.
    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_not_opened_and_counts_as_not_read() {
        let d = dir("fifo");
        std::fs::write(d.join("e.json"), EVENT).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(d.join("x.json")).status().unwrap().success());
        let store = EventStore::new(d.clone());
        let listed = within_five_seconds({ let s = EventStore::new(d.clone()); move || s.list(&range()).unwrap().len() });
        assert_eq!(listed, 1, "the event is listed, the pipe is not waited for");
        let gaps = within_five_seconds(move || store.gaps().unwrap());
        assert_eq!(gaps, CalendarGaps { unreadable: 1, repeating: 0 });
        let found = within_five_seconds({ let s = EventStore::new(d.clone()); move || s.find_by_remote_id("nobody").is_none() });
        assert!(found);
        let _ = std::fs::remove_dir_all(d);
    }

    /// An event is a few hundred bytes. One of 5 MB is read by nobody, and is not an event of this calendar.
    #[test]
    fn a_file_over_a_megabyte_is_not_read() {
        let d = dir("big");
        std::fs::write(d.join("e.json"), EVENT).unwrap();
        // Valid JSON of an event, padded in its description past the limit.
        let big = EVENT.replace(r#""description":"""#, &format!(r#""description":"{}""#, "x".repeat(5 * 1024 * 1024)));
        std::fs::write(d.join("big.json"), big).unwrap();
        let store = EventStore::new(d.clone());
        assert_eq!(store.list(&range()).unwrap().len(), 1);
        assert_eq!(store.gaps().unwrap(), CalendarGaps { unreadable: 1, repeating: 0 });
        assert!(store.get("big").is_none());
        // Just under the limit is read.
        let fits = EVENT.replace(r#""id":"e""#, r#""id":"fits""#).replace(r#""description":"""#, &format!(r#""description":"{}""#, "x".repeat(900 * 1024)));
        std::fs::write(d.join("fits.json"), fits).unwrap();
        assert_eq!(store.list(&range()).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(d);
    }

    /// A folder called x.json, and a link to a pipe, are not files of the store either.
    #[test]
    fn a_folder_or_a_link_to_something_that_is_not_a_file_is_not_read() {
        let d = dir("folder");
        std::fs::write(d.join("e.json"), EVENT).unwrap();
        std::fs::create_dir(d.join("sub.json")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/dev/zero", d.join("zero.json")).unwrap();
        }
        let store = EventStore::new(d.clone());
        let listed = within_five_seconds({ let s = EventStore::new(d.clone()); move || s.list(&range()).unwrap().len() });
        assert_eq!(listed, 1);
        let want = if cfg!(unix) { 2 } else { 1 };
        assert_eq!(within_five_seconds(move || store.gaps().unwrap()).unreadable, want);
        let _ = std::fs::remove_dir_all(d);
    }

    /// 20,000 files are read; the 20,001st and the rest are counted as not read, so the calendar is not whole.
    #[test]
    fn past_twenty_thousand_files_the_rest_count_as_not_read() {
        let d = dir("many");
        for i in 0..(MAX_EVENT_FILES + 5) {
            std::fs::write(d.join(format!("e{i}.json")), EVENT).unwrap();
        }
        let store = EventStore::new(d.clone());
        assert_eq!(store.list(&range()).unwrap().len(), MAX_EVENT_FILES);
        assert_eq!(store.gaps().unwrap(), CalendarGaps { unreadable: 5, repeating: 0 });
        let _ = std::fs::remove_dir_all(d);
    }

    /// An entry that would be over the limit is refused when it is made or changed, in words the person can use, and not said ok
    /// and then left out of every list because it can no longer be read.
    #[test]
    fn an_entry_that_would_be_too_long_to_read_back_is_refused_with_a_sentence() {
        let d = dir("toolong");
        let store = EventStore::new(d.clone());
        let long = "x".repeat(2 * 1024 * 1024);
        let said = "This entry is too long to save. Shorten its notes.";
        let create = |description: &str| -> CreateEventParams {
            serde_json::from_value(serde_json::json!({ "title": "Dentist", "start": "2026-12-29T09:00:00", "end": "2026-12-29T10:00:00", "description": description })).unwrap()
        };
        let err = store.create(&create(&long)).unwrap_err();
        assert_eq!(err.message, said);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "nothing was stored");
        // One that fits is made, and a change that would not fit leaves it as it was.
        let made = store.create(&create("short")).unwrap();
        let update: UpdateEventParams = serde_json::from_value(serde_json::json!({ "id": made.id, "description": long })).unwrap();
        assert_eq!(store.update(&update).unwrap_err().message, said);
        assert_eq!(store.get(&made.id).unwrap().description, "short");
        // A pulled event is refused the same way (a note of 2 MB at Google).
        let remote: UpsertRemoteEventParams = serde_json::from_value(serde_json::json!({ "remote_id": "g1", "title": "Dentist", "start": "2026-12-29T09:00:00", "end": "2026-12-29T10:00:00", "description": long })).unwrap();
        assert_eq!(store.upsert_remote(&remote).unwrap_err().message, said);
        assert_eq!(store.list(&range()).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(d);
    }
}
