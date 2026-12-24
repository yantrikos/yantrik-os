//! The shell's rules for Resident, apart from any window: who is given the day, when it is listed, and how the
//! shell's own records become the day's records (`yantrik_river::record`). The shell calls these; it decides nothing
//! else about the day.

use yantrik_river::record::{EventRec, Guard, MadeRec, Origin, PromiseRec};

/// Whether `app` (an id, a program, or a path to one) is Resident.
pub fn is_resident(app: &str) -> bool {
    let name = app.trim().rsplit('/').next().unwrap_or("").to_lowercase().replace('_', "-");
    name == "resident" || name == "yantrik-resident"
}

/// Whether Resident is listed (launcher, Lens, "open resident"): only when the switch is on. Every other app is.
pub fn listed(app: &str, switch_on: bool) -> bool {
    !is_resident(app) || switch_on
}

/// Whether a launch of `app` is given a pipe with the day in it: Resident, with the switch on, started on the
/// person's own desktop. A mind's launch (Mind View) gets no pipe, and no other app ever does.
pub fn gets_the_day(app: &str, switch_on: bool, in_mind_view: bool) -> bool {
    is_resident(app) && switch_on && !in_mind_view
}

/// Locked beats Private beats Open.
pub fn guard(private: bool, locked: bool) -> Guard {
    if locked {
        Guard::Locked
    } else if private {
        Guard::Private
    } else {
        Guard::Open
    }
}

/// What the shell does for a knot when the app asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// The Calendar app.
    Calendar,
    /// The Notes app: a promise is read from a note.
    Notes,
}

pub fn opens(origin: Origin) -> Option<Opens> {
    match origin {
        Origin::Event(_) => Some(Opens::Calendar),
        Origin::Promise(_) => Some(Opens::Notes),
        // No receipts screen exists yet, and no mail source is wired: nothing real to open.
        Origin::Made(_) | Origin::Mail(_) => None,
    }
}

pub fn openable(origin: Origin) -> bool {
    opens(origin).is_some()
}

/// `(minutes from midnight)` of an ISO timestamp on `today` (`YYYY-MM-DD`); `Err(true)` for another day.
fn minute_on(iso: &str, today: &str) -> Option<Result<f32, ()>> {
    let (date, time) = iso.split_once('T')?;
    let mut t = time.split(':');
    let (h, m): (u32, u32) = (t.next()?.parse().ok()?, t.next()?.get(..2)?.parse().ok()?);
    if h > 23 || m > 59 {
        return None;
    }
    Some(if date == today { Ok((h * 60 + m) as f32) } else { Err(()) })
}

/// A calendar event as a record of today. All-day events and events of another day are not knots.
pub fn event_rec(title: &str, start: &str, end: &str, all_day: bool, today: &str) -> Option<EventRec> {
    if all_day {
        return None;
    }
    let from = minute_on(start, today)?.ok()?;
    let to = match minute_on(end, today) {
        Some(Ok(m)) => m,
        Some(Err(())) => 1439.0,
        None => from,
    };
    Some(EventRec { title: title.to_string(), start: from, end: to.max(from) })
}

/// An open promise with a due time in `[midnight, midnight + one day)` (unix seconds).
pub fn promise_rec(title: &str, due_unix: f64, midnight: f64) -> Option<PromiseRec> {
    let into = due_unix - midnight;
    (0.0..86_400.0).contains(&into).then(|| PromiseRec { text: title.to_string(), due: (into / 60.0) as f32, done: false })
}

/// A receipt done today, in the receipt's own words: the app, what it did, and the object's label.
pub fn made_rec(app: &str, action: &str, label: &str, unix: u64, midnight: u64) -> Option<MadeRec> {
    let into = unix.checked_sub(midnight)?;
    if into >= 86_400 {
        return None;
    }
    let mut app_name = app.replace(['_', '-'], " ");
    if let Some(c) = app_name.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    let what = if label.trim().is_empty() { format!("{app_name}: {}", action.replace('_', " ")) } else { format!("{app_name}: {}, {}", action.replace('_', " "), label.trim()) };
    Some(MadeRec { what, at: (into / 60) as f32 })
}
