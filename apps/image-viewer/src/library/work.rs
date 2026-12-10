//! The library's work on disk. Every function here blocks on files or a decoder, so each is
//! called from a job, never from the UI thread.

use std::path::Path;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use yantrik_photos::index::{read_file, Index};
use yantrik_photos::words;
use yantrik_photos::{scan, Picture};

use super::Places;
use crate::picture::Pixels;

fn words_places(p: &Places) -> words::Places {
    words::Places { downloads: p.roots.downloads.iter().cloned().collect(), studio: p.roots.studio() }
}

/// The last index, as it was left: the wall is drawn from this at once.
pub fn load(places: &Places) -> Result<Vec<Picture>, String> {
    let index = Index::open_or_rebuild(&places.db).map_err(|e| e.to_string())?;
    index.pictures().map_err(|e| e.to_string())
}

/// List the folders, bring the index to them (reading only what is new or changed) and give the
/// pictures back, newest first, with whether the listing was cut at its cap.
pub fn sync(places: &Places) -> Result<(Vec<Picture>, bool), String> {
    let found = scan::scan(&places.roots);
    let mut index = Index::open_or_rebuild(&places.db).map_err(|e| e.to_string())?;
    let stats = index.sync(&found.files, &words_places(places), |p| read_file(p)).map_err(|e| e.to_string())?;
    tracing::info!(added = stats.added, changed = stats.changed, removed = stats.removed, capped = found.capped, "The photo library was brought up to date");
    Ok((index.pictures().map_err(|e| e.to_string())?, found.capped))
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
