//! The words in pictures: what is read of one picture, how a picture is made ready for the reader,
//! and the one step the worker repeats (find the next unread picture, read it, keep what it said).
//!
//! The reader itself is not here: a step is given a function that reads a picture file and says
//! its lines (`yantrik-ocr-client` in the app, a fake in a test). This crate names no reader and no
//! network, and the words go only into the library's own database.

use std::path::{Path, PathBuf};

use crate::index::Index;

/// The most of a picture's words that is kept, in characters.
pub const MOST_CHARS: usize = 4000;
/// A picture longer than this on its long edge is scaled down before it is read.
pub const LONG_EDGE: u32 = 2000;

/// The lines a reader found, as the text kept: one per line, in the order given, blank lines left
/// out, cut at [`MOST_CHARS`] characters (the line that crosses the cut is cut, not dropped).
pub fn gather(lines: &[String]) -> String {
    let mut out = String::new();
    let mut chars = 0;
    for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        let sep = usize::from(!out.is_empty());
        if chars + sep >= MOST_CHARS {
            break;
        }
        if sep == 1 {
            out.push('\n');
        }
        let room = MOST_CHARS - chars - sep;
        let take: String = line.chars().take(room).collect();
        chars += sep + take.chars().count();
        out.push_str(&take);
    }
    out
}

/// A picture ready for the reader: the file itself, or a scaled-down copy that is deleted when
/// this is dropped.
#[derive(Debug)]
pub struct Ready {
    file: PathBuf,
    temp: bool,
}

impl Ready {
    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn is_copy(&self) -> bool {
        self.temp
    }
}

impl Drop for Ready {
    fn drop(&mut self) {
        if self.temp {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// Make the picture at `path` (`width` x `height` as the index holds them, 0 when unknown) ready
/// to be read. One whose long edge is within [`LONG_EDGE`] is read as it is; a larger one is scaled
/// down into `scratch` (a private folder of the library's own). A file that is not a picture
/// the thumbnail maker could open is an error: it has no words to read.
pub fn prepare(path: &Path, width: u32, height: u32, scratch: &Path) -> Result<Ready, String> {
    use yantrik_bench::thumbs as maker;
    if path.file_name().and_then(|n| maker::source_of(&n.to_string_lossy())) != Some(maker::Source::Image) {
        return Err("not a picture the library can read".into());
    }
    if width > 0 && height > 0 && width.max(height) <= LONG_EDGE {
        return Ok(Ready { file: path.to_path_buf(), temp: false });
    }
    let file = maker::open_regular(path).map_err(|e| format!("{e:?}"))?;
    if file.metadata().map_err(|e| e.to_string())?.len() > maker::MAX_SOURCE_BYTES {
        return Err("the file is too big to read".into());
    }
    let mut reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(maker::MAX_DIMENSION);
    limits.max_image_height = Some(maker::MAX_DIMENSION);
    limits.max_alloc = Some(maker::MAX_DECODE_BYTES);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let img = if img.width().max(img.height()) > LONG_EDGE { img.resize(LONG_EDGE, LONG_EDGE, image::imageops::FilterType::Triangle) } else { img };
    crate::private::dir(scratch);
    let copy = scratch.join(format!("reading-{}.png", std::process::id()));
    img.to_rgb8().save_with_format(&copy, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    crate::private::file(&copy);
    Ok(Ready { file: copy, temp: true })
}

/// What one step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Nothing is waiting to be read.
    Done,
    /// This picture was read, and had this many characters of words (0: none, and not read again).
    Read { id: u64, chars: usize },
    /// This picture cannot be read at all (not a picture the library can open): kept as read with
    /// no words, so it is not tried again until the file changes.
    Unreadable { id: u64 },
    /// The picture changed while it was being read: it is read again from the start.
    Changed { id: u64 },
    /// The reader failed (not started, did not answer): nothing is kept, and the same picture is
    /// asked for again when the caller tries again.
    Failed(String),
}

/// Read the newest picture whose words are not read, and keep what was read. `read` reads a picture
/// file and says its lines; `scratch` is where a scaled-down copy is made; `now` is the time kept
/// as when it was read.
pub fn step(index: &mut Index, read: &dyn Fn(&Path) -> Result<Vec<String>, String>, scratch: &Path, now: i64) -> rusqlite::Result<Step> {
    let Some(p) = index.unread(1)?.into_iter().next() else { return Ok(Step::Done) };
    let ready = match prepare(&p.path, p.width, p.height, scratch) {
        Ok(ready) => ready,
        Err(why) => {
            tracing::debug!(file = %p.path.display(), error = %why, "A picture could not be made ready to read");
            index.store_words(p.id, p.mtime_ns, p.size, "", now)?;
            return Ok(Step::Unreadable { id: p.id });
        }
    };
    let lines = read(ready.file());
    drop(ready);
    let lines = match lines {
        Ok(lines) => lines,
        Err(why) => return Ok(Step::Failed(why)),
    };
    let body = gather(&lines);
    Ok(if index.store_words(p.id, p.mtime_ns, p.size, &body, now)? {
        Step::Read { id: p.id, chars: body.chars().count() }
    } else {
        Step::Changed { id: p.id }
    })
}

#[cfg(test)]
mod tests;
