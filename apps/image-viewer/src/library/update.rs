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
/// The river's month in view is set at most this often.
pub const HERE_EVERY: Duration = Duration::from_millis(100);
const HERE_LATER: TimerId = TimerId("image-viewer.river-here");

pub fn update(m: &mut Model, command: Command, fx: &mut Effects<ImageViewer>) -> Result<(), Refused> {
    match command {
        Command::LibraryOn => {
            m.library.on = true;
            fx.changed(PART_MODE);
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
                    m.library.pics = std::sync::Arc::new(pics);
                    m.library.capped = capped;
                    m.library.ready = true;
                    // An answer on the wall is asked again of the new list.
                    if let Some(q) = m.library.question.take() {
                        m.library.ask(&q.text);
                    }
                    if m.library.selected.is_some_and(|id| m.library.pic(id).is_none()) {
                        m.library.selected = None;
                        m.library.preview = None;
                        fx.changed(PART_BACK);
                    }
                    m.library.relayout();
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
            } else {
                // The wall is up from the last index; now the folders.
                list_folders(m, fx);
            }
            fx.changed(PART_LIBRARY);
        }
        Command::Layout { width, density } => {
            m.library.width = width;
            m.library.density = density;
            if m.library.ready {
                m.library.relayout();
                fx.changed(PART_ROWS);
            }
        }
        Command::Select(id) => select(m, fx, id)?,
        Command::SelectPath(path) => {
            let Some(id) = m.library.by_path(&path).map(|p| p.id) else {
                return Err(Refused::new(
                    "not_in_library",
                    if m.library.ready { "that picture is not in the library" } else { "the library is still being read" },
                ));
            };
            select(m, fx, id)?;
        }
        Command::Previewed { id, pixels, verdict } => {
            if m.library.selected == Some(id) {
                m.library.preview = pixels.map(|p| (id, p));
                m.library.selected_ok = Some((id, verdict));
                fx.changed(PART_BACK);
            }
        }
        Command::OpenTile(id) => {
            let Some(path) = m.library.pic(id).map(|p| p.path.clone()) else {
                return Err(Refused::new("not_in_library", "that picture is not in the library"));
            };
            crate::update::start_open(m, fx, path, OpenAs::Asked);
        }
        Command::Ask(text) => {
            m.library.ask(&text);
            m.library.relayout();
            m.library.scroll_to = 0.0;
            fx.changed(PART_ROWS);
            fx.changed(PART_SCROLL);
        }
        Command::ClearAsk => {
            if m.library.question.take().is_some() {
                m.library.relayout();
                fx.changed(PART_ROWS);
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
                        m.library.river_here = here;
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
        move |_| Command::Listed { run, outcome: work::load(&places).map(|p| (p, false)), fresh: false },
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
        move |_| Command::Listed { run, outcome: work::sync(&places), fresh: true },
    );
}

fn select(m: &mut Model, fx: &mut Effects<ImageViewer>, id: u64) -> Result<(), Refused> {
    let Some(path) = m.library.pic(id).map(|p| p.path.clone()) else {
        return Err(Refused::new("not_in_library", "that picture is not in the library"));
    };
    m.library.selected = Some(id);
    m.library.preview = None;
    m.library.selected_ok = None;
    fx.changed(PART_BACK);
    let Some(places) = m.library.places.clone() else { return Ok(()) };
    fx.spawn_keyed_or(
        PREVIEW,
        Concurrency::ReplacePrevious,
        Command::Previewed { id, pixels: None, verdict: Err(crate::open::UNREADABLE.into()) },
        move |_| {
            let (pixels, verdict) = work::preview(&places, &path);
            Command::Previewed { id, pixels, verdict }
        },
    );
    Ok(())
}
