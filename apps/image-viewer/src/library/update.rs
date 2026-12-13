//! The library's commands, applied by `update`.

use std::time::{Duration, Instant};

use yantrik_app::effects::Effects;
use yantrik_app::intents::Origin;
use yantrik_app::jobs::{Concurrency, JobKey, Scope};
use yantrik_app::timers::TimerId;
use yantrik_app::Refused;

use super::work;
use crate::model::{
    Command, Model, OpenAs, PART_BACK, PART_HERE, PART_LIBRARY, PART_MODE, PART_ROWS, PART_SCROLL,
};
use crate::ImageViewer;

/// The index is read, then the folders are listed: one at a time, the newest asked for.
const LISTING: JobKey = JobKey { feature: "library-listing", scope: Scope::App };
/// One preview at a time.
const PREVIEW: JobKey = JobKey { feature: "library-preview", scope: Scope::App };
/// The words are read one job at a time, the newest asked for.
const READING: JobKey = JobKey { feature: "library-reading", scope: Scope::App };
/// A question's words are looked up in the index one at a time too.
const WORDS: JobKey = JobKey { feature: "library-words", scope: Scope::App };
/// The next picture is read after this pause, so the machine is left to the person in between.
const READ_PAUSE: Duration = Duration::from_millis(250);
/// When the reader failed, and when the battery was low, the next try comes after this long.
const READ_RETRY: Duration = Duration::from_secs(30);
const READ_BATTERY: Duration = Duration::from_secs(60);
/// The reader failing this many times in a row ends the reading until the library is next listed.
const MOST_FAILURES: u8 = 3;
const READ_LATER: TimerId = TimerId("image-viewer.read-next");
/// The river's month in view is set at most this often.
pub const HERE_EVERY: Duration = Duration::from_millis(100);
const HERE_LATER: TimerId = TimerId("image-viewer.river-here");
/// The layout waits for the last width asked (a timer of no delay, replaced by the next ask).
const LAYOUT_LATER: TimerId = TimerId("image-viewer.layout");
/// How long a press waits before its details open: Slint's default double-click interval
/// (`platform().click_interval()`, 500 ms). The details change the wall's width or cover its right
/// side, so opening them before a possible second press would send that press to another tile.
pub const CLICK_INTERVAL: Duration = Duration::from_millis(500);
const INSPECT_LATER: TimerId = TimerId("image-viewer.inspect");

pub fn update(m: &mut Model, command: Command, fx: &mut Effects<ImageViewer>) -> Result<(), Refused> {
    match command {
        Command::LibraryOn => {
            m.library.on = true;
            m.library.closing = false;
            fx.changed(PART_MODE);
            // The wall comes back where it was left, with its choice and its details as they were.
            if m.library.ready {
                set_scroll(m, m.library.scroll_y);
                fx.changed(PART_SCROLL);
            }
            refresh(m, fx);
            if matches!(fx.origin(), Origin::Surface { .. }) {
                crate::update::raise(m, fx);
            }
        }
        Command::Listed { run, outcome, fresh } => {
            if run != m.library.run {
                return Ok(());
            }
            match outcome {
                Ok((pics, capped)) => {
                    let place = m.library.anchor();
                    m.library.set_pics(pics);
                    m.library.capped = capped;
                    m.library.ready = true;
                    // An answer on the wall is asked again of the new list.
                    if let Some(q) = m.library.question.take() {
                        m.library.ask(&q.text, q.by_agent);
                        look_up_words(m, fx);
                    }
                    if m.library.selected.is_some_and(|id| m.library.pic(id).is_none()) {
                        m.library.selected = None;
                        m.library.preview = None;
                        m.library.inspector_open = false;
                        fx.changed(PART_BACK);
                    }
                    m.library.relayout();
                    m.library.settle_inspector();
                    // A listing that adds or drops pictures keeps the wall where it was.
                    if let Some(y) = place.and_then(|a| m.library.keep_place(a)) {
                        if m.library.question.is_none() {
                            set_scroll(m, y);
                            fx.changed(PART_SCROLL);
                        }
                    }
                    fx.changed(PART_ROWS);
                }
                Err(why) => {
                    tracing::warn!(error = %why, "the photo library could not be read");
                    m.library.ready = true;
                    fx.changed(PART_LIBRARY);
                }
            }
            if fresh {
                m.library.working = false;
                start_reading(m, fx);
            } else {
                // The wall is up from the last index; now the folders.
                list_folders(m, fx);
            }
            fx.changed(PART_LIBRARY);
        }
        Command::Layout { width, density } => {
            // Only the last value asked is laid out: a drag of the window's edge asks for many.
            // A width the rows are already laid out for asks for nothing (the wall asks again when
            // it is made, and when a window is dragged back to where it was).
            m.library.width = width;
            m.library.density = density;
            fx.unchanged();
            if m.library.ready {
                if m.library.laid == Some((width, density)) {
                    fx.stop_timer(LAYOUT_LATER);
                } else {
                    fx.after(LAYOUT_LATER, Duration::ZERO, Command::Relayout);
                }
            }
        }
        Command::Relayout => {
            if m.library.ready {
                if let Some(y) = m.library.reflow() {
                    set_scroll(m, y);
                    fx.changed(PART_SCROLL);
                }
                fx.changed(PART_ROWS);
            }
        }
        Command::Viewport(height) => {
            m.library.view_h = height;
            fx.unchanged();
        }
        Command::Select(id) => select(m, fx, id)?,
        Command::Choose(id) => {
            select(m, fx, id)?;
            fx.after(INSPECT_LATER, CLICK_INTERVAL, Command::Inspect(id));
        }
        Command::ChooseNow(id) => {
            fx.stop_timer(INSPECT_LATER);
            select(m, fx, id)?;
            m.library.inspector_open = true;
        }
        Command::Inspect(id) => {
            if m.library.selected == Some(id) && !m.library.inspector_open {
                m.library.inspector_open = true;
                fx.changed(PART_BACK);
            } else {
                fx.unchanged();
            }
        }
        Command::CloseInspector => {
            fx.stop_timer(INSPECT_LATER);
            if m.library.inspector_open {
                m.library.inspector_open = false;
                fx.changed(PART_BACK);
            } else {
                fx.unchanged();
            }
        }
        Command::SelectPath(path) => {
            // An agent is told one thing for "not in the library" and "not shown to an agent":
            // a refusal must not say whether a path is in the library.
            let agent = matches!(fx.origin(), Origin::Surface { agent: true });
            let Some(id) = m.library.by_path(&path).filter(|p| !agent || p.agent_ok).map(|p| p.id) else {
                return Err(if !m.library.ready {
                    Refused::new("not_in_library", "the library is still being read")
                } else if agent {
                    Refused::new("not_shown", "that picture is not one an agent is shown")
                } else {
                    Refused::new("not_in_library", "that picture is not in the library")
                });
            };
            select(m, fx, id)?;
        }
        Command::Previewed { id, pixels, verdict, words } => {
            if m.library.selected == Some(id) {
                m.library.preview = pixels.map(|p| (id, p));
                m.library.selected_ok = Some((id, verdict));
                m.library.back_words = Some((id, words));
                fx.changed(PART_BACK);
            }
        }
        Command::OpenTile(id) => {
            let Some(path) = m.library.pic(id).map(|p| p.path.clone()) else {
                return Err(Refused::new("not_in_library", "that picture is not in the library"));
            };
            fx.stop_timer(INSPECT_LATER);
            crate::update::start_open(m, fx, path, OpenAs::Asked);
        }
        Command::Ask(text) => {
            m.library.ask(&text, matches!(fx.origin(), Origin::Surface { agent: true }));
            // What is on the wall now is by name, folder and day; the words in pictures follow.
            look_up_words(m, fx);
            m.library.relayout();
            m.library.settle_inspector();
            m.library.scroll_to = 0.0;
            m.library.scroll_y = 0.0;
            // The answer is shown from its top: that is where the river says the wall is.
            m.library.river_here = m.library.month_at(0.0).to_string();
            fx.changed(PART_HERE);
            fx.changed(PART_ROWS);
            fx.changed(PART_SCROLL);
        }
        Command::ClearAsk => {
            if m.library.question.take().is_some() {
                m.library.relayout();
                fx.changed(PART_ROWS);
            }
        }
        Command::WordHits { terms, sets } => {
            if m.library.looking.as_ref() == Some(&terms) {
                m.library.looking = None;
            }
            if sets.len() != terms.len() {
                return Ok(());
            }
            m.library.word_sets = Some((terms.clone(), sets));
            if let Some(q) = m.library.question.take().filter(|q| q.asked.words == terms) {
                m.library.ask(&q.text, q.by_agent);
                m.library.relayout();
                if m.library.settle_inspector() {
                    fx.changed(PART_BACK);
                }
                fx.changed(PART_ROWS);
            }
            // Asked for again while this ran: the answer catches up with what was read since.
            if m.library.look_again.take().as_ref() == Some(&terms) {
                look_up_words(m, fx);
            }
        }
        Command::Counted { run, unread } => {
            if run != m.library.read_run || m.library.closing {
                return Ok(());
            }
            m.library.unread = unread;
            // No text reader on this machine: the words are not read, and nothing says they are.
            // One reader for the window: a fresh listing keeps the one it has.
            if m.library.reader.is_none() {
                m.library.reader = m.library.places.as_ref().and_then(work::reader_for);
            }
            m.library.reading = unread > 0 && m.library.reader.is_some();
            fx.changed(PART_LIBRARY);
            if m.library.reading {
                read_next(m, fx);
            }
        }
        Command::ReadNext { run } => {
            if run == m.library.read_run {
                read_next(m, fx);
            }
        }
        Command::WordsRead { run, step } => {
            if run != m.library.read_run || m.library.closing {
                return Ok(());
            }
            m.library.read_job = None;
            m.library.unread = step.left;
            if !step.read.is_empty() {
                m.library.reading = true;
                m.library.read_failures = 0;
                if let Some((_, body)) = step.read.iter().find(|(id, _)| m.library.selected == Some(*id)) {
                    m.library.back_words = m.library.selected.map(|id| (id, Some(body.clone())));
                    fx.changed(PART_BACK);
                }
                // What is on the wall asks again: the pictures just read may answer it.
                look_up_words(m, fx);
            }
            use work::End;
            match step.end {
                End::More => fx.after(READ_LATER, READ_PAUSE, Command::ReadNext { run }),
                End::Done => {
                    m.library.reading = false;
                    m.library.unread = 0;
                }
                End::Failed(why) => {
                    m.library.read_failures += 1;
                    tracing::warn!(error = %why, tries = m.library.read_failures, "The words in a picture could not be read");
                    if m.library.read_failures < MOST_FAILURES {
                        fx.after(READ_LATER, READ_RETRY, Command::ReadNext { run });
                    } else {
                        m.library.reading = false;
                    }
                }
                End::LowBattery => {
                    m.library.reading = false;
                    fx.after(READ_LATER, READ_BATTERY, Command::ReadNext { run });
                }
                End::NoReader => m.library.reading = false,
                End::Stopped => {}
            }
            fx.changed(PART_LIBRARY);
        }
        Command::Closing(window) => {
            stop_reading(m, fx);
            match window {
                Some(window) => fx.close(window),
                None => fx.exit(),
            }
        }
        Command::Jump(key) => {
            if let Some(top) = m.library.scroll_for_month(&key) {
                // The window moves when the number changes, so a second jump to the same place
                // after the person scrolled away is a hair different.
                m.library.scroll_flip = !m.library.scroll_flip;
                m.library.scroll_to = top + if m.library.scroll_flip { 0.01 } else { 0.0 };
                fx.changed(PART_SCROLL);
            }
        }
        Command::Scrolled(y) => {
            // Where the wall is, at once: the layout keeps its place by this.
            m.library.scroll_y = y;
            let now = Instant::now();
            match m.here_set {
                Some(last) if now.duration_since(last) < HERE_EVERY => {
                    // Too soon: once more when the tenth of a second is up, if nothing has since.
                    fx.after(HERE_LATER, HERE_EVERY - now.duration_since(last), Command::Scrolled(y));
                }
                _ => {
                    m.here_set = Some(now);
                    let here = m.library.month_at(y);
                    if here != m.library.river_here {
                        m.library.river_here = here.to_string();
                        fx.changed(PART_HERE);
                    }
                }
            }
        }
        Command::ShowInFolder(id) => {
            let Some(path) = m.library.pic(id).map(|p| p.path.clone()) else {
                return Err(Refused::new("not_in_library", "that picture is not in the library"));
            };
            // As the Downloads app does it: the folder, in whatever the system opens folders with.
            if let Some(dir) = path.parent() {
                if let Err(e) = std::process::Command::new("xdg-open").arg(dir).spawn() {
                    tracing::warn!(error = %e, folder = %dir.display(), "could not open the folder");
                }
            }
        }
        _ => unreachable!("not a library command"),
    }
    Ok(())
}

/// Tell the wall to scroll to `y`. The wall moves when the number changes, so a second ask for
/// the same place after the person scrolled away is a hair different.
fn set_scroll(m: &mut Model, y: f32) {
    m.library.scroll_flip = !m.library.scroll_flip;
    m.library.scroll_to = y + if m.library.scroll_flip { 0.01 } else { 0.0 };
    m.library.scroll_y = y;
}

/// Read the index (once), then list the folders and bring it up to date.
fn refresh(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    let Some(places) = m.library.places.clone() else {
        m.library.ready = true;
        fx.changed(PART_LIBRARY);
        return;
    };
    m.library.run += 1;
    let run = m.library.run;
    if m.library.ready {
        list_folders(m, fx);
        return;
    }
    fx.spawn_keyed_or(
        LISTING,
        Concurrency::ReplacePrevious,
        Command::Listed { run, outcome: Err("the library was not read".into()), fresh: false },
        move |cancel| Command::Listed { run, outcome: work::load(&places, cancel).map(|p| (p, false)), fresh: false },
    );
}

fn list_folders(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    let Some(places) = m.library.places.clone() else { return };
    let run = m.library.run;
    m.library.working = true;
    fx.changed(PART_LIBRARY);
    fx.spawn_keyed_or(
        LISTING,
        Concurrency::ReplacePrevious,
        Command::Listed { run, outcome: Err("the folders were not listed".into()), fresh: true },
        move |cancel| Command::Listed { run, outcome: work::sync(&places, cancel), fresh: true },
    );
}

/// Count what waits to be read, then read it, one picture at a time. Called when the folders have
/// been listed: new pictures are waiting then, and the reading that was going is replaced.
fn start_reading(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    let Some(places) = m.library.places.clone().filter(|_| !m.library.closing) else { return };
    m.library.read_run += 1;
    m.library.read_failures = 0;
    let run = m.library.read_run;
    fx.stop_timer(READ_LATER);
    m.library.read_job = Some(fx.spawn_keyed_or(
        READING,
        Concurrency::ReplacePrevious,
        Command::Counted { run, unread: 0 },
        move |_| Command::Counted { run, unread: work::unread_count(&places) },
    ));
}

/// One reading job: pictures newest first until a few seconds have passed.
fn read_next(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    let (Some(places), Some(client)) = (m.library.places.clone(), m.library.reader.clone()) else { return };
    if m.library.closing {
        return;
    }
    let tries = m.library.tries.clone();
    let run = m.library.read_run;
    let stopped = work::Reading { read: Vec::new(), left: m.library.unread, end: work::End::Stopped };
    m.library.read_job = Some(fx.spawn_keyed_or(
        READING,
        Concurrency::ReplacePrevious,
        Command::WordsRead { run, step: stopped },
        move |cancel| Command::WordsRead { run, step: work::read_words(&places, &client, &tries, cancel, std::path::Path::new(work::POWER_SUPPLY)) },
    ));
}

/// Look up the words of the question on the wall in the pictures' own words.
fn look_up_words(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    let (Some(places), Some(terms)) = (m.library.places.clone(), m.library.question_words()) else { return };
    // The same words are not looked up again while that lookup runs: it will say what it finds.
    if m.library.looking.as_ref() == Some(&terms) {
        // Words may have been stored since that lookup began: it is followed by one more.
        m.library.look_again = Some(terms);
        return;
    }
    m.library.looking = Some(terms.clone());
    fx.spawn_keyed_or(
        WORDS,
        Concurrency::ReplacePrevious,
        Command::WordHits { terms: terms.clone(), sets: Vec::new() },
        move |cancel| Command::WordHits { sets: work::word_hits(&places, &terms, cancel), terms },
    );
}

/// The window is going: the reading stops, and the text reader's process with it.
fn stop_reading(m: &mut Model, fx: &mut Effects<ImageViewer>) {
    m.library.closing = true;
    m.library.read_run += 1;
    m.library.reading = false;
    fx.changed(PART_LIBRARY);
    fx.stop_timer(READ_LATER);
    if let Some(job) = m.library.read_job.take() {
        fx.cancel(job);
    }
    if let Some(reader) = m.library.reader.take() {
        reader.stop();
    }
}

fn select(m: &mut Model, fx: &mut Effects<ImageViewer>, id: u64) -> Result<(), Refused> {
    let Some(path) = m.library.pic(id).map(|p| p.path.clone()) else {
        return Err(Refused::new("not_in_library", "that picture is not in the library"));
    };
    m.library.selected = Some(id);
    m.library.preview = None;
    m.library.selected_ok = None;
    m.library.back_words = None;
    fx.changed(PART_BACK);
    let Some(places) = m.library.places.clone() else { return Ok(()) };
    fx.spawn_keyed_or(
        PREVIEW,
        Concurrency::ReplacePrevious,
        Command::Previewed { id, pixels: None, verdict: Err(crate::open::UNREADABLE.into()), words: None },
        move |_| {
            let (pixels, verdict, words) = work::preview(&places, id, &path);
            Command::Previewed { id, pixels, verdict, words }
        },
    );
    Ok(())
}
