//! The library's work on disk. Every function here blocks on files or a decoder, so each is
//! called from a job, never from the UI thread.

use std::path::Path;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use yantrik_app::jobs::Cancel;
use yantrik_photos::index::{read_file, Index};
use yantrik_photos::words;
use yantrik_photos::{scan, Picture};

use super::Places;
use crate::picture::Pixels;

fn words_places(p: &Places) -> words::Places {
    words::Places { downloads: p.roots.downloads.iter().cloned().collect(), studio: p.roots.studio() }
}

/// Say, for each picture, whether a mind may be told of it: the rule the viewer's `open` keeps
/// (`home_paths::may_read_file`), read off the disk here and kept on the picture, so a search by
/// a mind can match and count only those. Stops when `cancel` is set (the rest stay "no").
fn mark_agent_ok(pics: &mut [Picture], cancel: &Cancel) {
    for p in pics {
        if cancel.is_set() {
            return;
        }
        p.agent_ok = crate::agent_rule::verdict(&p.path).is_ok();
    }
}

/// The last index, as it was left: the wall is drawn from this at once.
pub fn load(places: &Places, cancel: &Cancel) -> Result<Vec<Picture>, String> {
    let index = Index::open_or_rebuild(&places.db).map_err(|e| e.to_string())?;
    let mut pics = index.pictures().map_err(|e| e.to_string())?;
    mark_agent_ok(&mut pics, cancel);
    Ok(pics)
}

/// List the folders, bring the index to them (reading only what is new or changed) and give the
/// pictures back, newest first, with whether the listing was cut at its cap. Stops early (with
/// what is done) when `cancel` is set: a replaced job or a closed window reads the disk no more.
pub fn sync(places: &Places, cancel: &Cancel) -> Result<(Vec<Picture>, bool), String> {
    let found = scan::scan_until(&places.roots, || cancel.is_set());
    let mut index = Index::open_or_rebuild(&places.db).map_err(|e| e.to_string())?;
    // A scan that was cut short lists too little: syncing it would drop what it did not reach.
    if cancel.is_set() {
        return Err("the listing was stopped".into());
    }
    let stats = index.sync(&found.files, &words_places(places), |p| read_file(p), || cancel.is_set()).map_err(|e| e.to_string())?;
    tracing::info!(added = stats.added, changed = stats.changed, removed = stats.removed, capped = found.capped, "The photo library was brought up to date");
    let mut pics = index.pictures().map_err(|e| e.to_string())?;
    mark_agent_ok(&mut pics, cancel);
    Ok((pics, found.capped))
}

/// The back's 640 px picture, and whether an agent may be shown the file.
pub fn preview(places: &Places, path: &Path) -> (Option<Pixels>, Result<(), String>) {
    let verdict = crate::agent_rule::verdict(path);
    let pixels = match yantrik_photos::thumbs::preview(&places.thumbs, path) {
        Ok(t) => Some(Pixels(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&t.rgba, t.width, t.height))),
        Err(e) => {
            tracing::debug!(file = %path.display(), error = %e, "No preview for this picture");
            None
        }
    };
    (pixels, verdict)
}
