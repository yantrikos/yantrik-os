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
    let clean: Vec<String> = lines.iter().map(|l| plain(l)).collect();
    for line in clean.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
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

/// Read text with what is not text taken out: control characters other than newline and tab, and
/// the bidirectional overrides and isolates (U+202A to U+202E, U+2066 to U+2069), which would
/// make the back's selectable field show something other than what is stored.
pub fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| {
            let control = c.is_control() && !matches!(c, '\n' | '\t');
            let bidi = matches!(*c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
            !control && !bidi
        })
        .collect()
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

/// Why a picture could not be made ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotReady {
    /// The picture itself: not one the reader can open, too big, or it will not decode. It has no
    /// words to read, and says the same every time.
    Unreadable(String),
    /// Not the picture's doing: the scratch folder cannot be written, the disk is full, the name
    /// was taken. Nothing is kept for the picture, and it is tried again.
    Failed(String),
}

/// Make the picture at `path` (`width` x `height` as the index holds them, 0 when unknown) ready
/// to be read. One whose long edge is within [`LONG_EDGE`] is read as it is; a larger one is scaled
/// down into `scratch` (a private folder of the library's own). A decode error is
/// [`NotReady::Unreadable`]; anything after the decode is [`NotReady::Failed`].
pub fn prepare(path: &Path, width: u32, height: u32, scratch: &Path) -> Result<Ready, NotReady> {
    use yantrik_bench::thumbs as maker;
    let bad = |why: String| NotReady::Unreadable(why);
    if path.file_name().and_then(|n| maker::source_of(&n.to_string_lossy())) != Some(maker::Source::Image) {
        return Err(bad("not a picture the library can read".into()));
    }
    if width > 0 && height > 0 && width.max(height) <= LONG_EDGE {
        return Ok(Ready { file: path.to_path_buf(), temp: false });
    }
    let file = maker::open_regular(path).map_err(|e| bad(format!("{e:?}")))?;
    if file.metadata().map_err(|e| bad(e.to_string()))?.len() > maker::MAX_SOURCE_BYTES {
        return Err(bad("the file is too big to read".into()));
    }
    let mut reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format().map_err(|e| bad(e.to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(maker::MAX_DIMENSION);
    limits.max_image_height = Some(maker::MAX_DIMENSION);
    limits.max_alloc = Some(maker::MAX_DECODE_BYTES);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| bad(e.to_string()))?;
    let img = if img.width().max(img.height()) > LONG_EDGE { img.resize(LONG_EDGE, LONG_EDGE, image::imageops::FilterType::Triangle) } else { img };
    copy_of(&img, scratch).map_err(NotReady::Failed)
}

/// A picture in a file of its own in `scratch`: a name for each (this process and a counter), made
/// new with mode 0600 before anything is written, so two readings never share a copy and no one
/// can plant one. It is removed when the [`Ready`] is dropped, whatever happens next.
fn copy_of(img: &image::DynamicImage, scratch: &Path) -> Result<Ready, String> {
    use std::os::unix::fs::OpenOptionsExt;
    static COPIES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    crate::private::dir(scratch);
    let copy = scratch.join(format!("reading-{}-{}.png", std::process::id(), COPIES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut made = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&copy).map_err(|e| e.to_string())?;
    let ready = Ready { file: copy, temp: true };
    let mut png = std::io::Cursor::new(Vec::new());
    img.to_rgb8().write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut made, png.get_ref()).map_err(|e| e.to_string())?;
    Ok(ready)
}

/// A tiny picture of a known size, to ask a reader whether it can read anything at all (see
/// [`step`]). Made as any other copy, and removed as one.
fn probe(scratch: &Path) -> Result<Ready, String> {
    copy_of(&image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(16, 16, image::Rgb([255, 255, 255]))), scratch)
}

/// Remove scaled-down copies a process that was killed left behind. Called when the library
/// opens, before anything is read.
pub fn sweep(scratch: &Path) {
    let Ok(dir) = std::fs::read_dir(scratch) else { return };
    for entry in dir.flatten() {
        if entry.file_name().to_string_lossy().starts_with("reading-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// How a reader failed on a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadFailure {
    /// The reader says it cannot read this picture: read, no words, not asked again.
    Unreadable(String),
    /// The reader stopped or did not answer while it had this picture: a picture that does this
    /// twice is kept as unreadable.
    Crashed(String),
    /// No reader could be started: nothing to do with any picture.
    Unavailable(String),
}

/// How many times the reader failed on each picture, in memory.
#[derive(Debug, Default)]
pub struct Tries(std::sync::Mutex<std::collections::HashMap<u64, u8>>);

/// A picture whose reading crashed or timed out this many times is kept as unreadable.
pub const MOST_TRIES: u8 = 2;

impl Tries {
    fn failed(&self, id: u64) -> u8 {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = map.entry(id).or_insert(0);
        *n += 1;
        *n
    }

    fn forget(&self, id: u64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    }
}

/// What one step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Nothing is waiting to be read.
    Done,
    /// This picture was read, and these are its words (empty: none, and it is not read again).
    Read { id: u64, body: String },
    /// This picture cannot be read (not one the reader can open, or it crashed the reader twice):
    /// kept as read with no words, so it is not tried again until the file changes.
    Unreadable { id: u64 },
    /// The picture changed while it was being read: it is read again from the start.
    Changed { id: u64 },
    /// The reader stopped on this picture, once: it is asked again, and the second time it is
    /// `Unreadable`.
    Crashed { id: u64 },
    /// The job was asked to stop after the read: nothing was kept.
    Stopped,
    /// No reader could be started (or the index failed): nothing is kept, and the same picture is
    /// asked for again when the caller tries again.
    Failed(String),
}

/// Read the newest picture whose words are not read, and keep what was read. `read` reads a picture
/// file and says its lines; `scratch` is where a scaled-down copy is made; `now` is the time kept
/// as when it was read; `cancelled` is asked after the read and before anything is kept, so a job
/// that was replaced keeps nothing.
///
/// The scaling runs on the caller's thread at its own priority: only the reader's process is
/// made nice (`Client::at_low_priority`). It is bounded by the thumbnail maker's limits.
pub fn step(
    index: &mut Index,
    read: &dyn Fn(&Path) -> Result<Vec<String>, ReadFailure>,
    scratch: &Path,
    now: i64,
    tries: &Tries,
    cancelled: &dyn Fn() -> bool,
) -> rusqlite::Result<Step> {
    let Some(p) = index.unread(1)?.into_iter().next() else { return Ok(Step::Done) };
    let ready = match prepare(&p.path, p.width, p.height, scratch) {
        Ok(ready) => ready,
        Err(NotReady::Unreadable(why)) => {
            tracing::debug!(file = %p.path.display(), error = %why, "A picture could not be made ready to read");
            index.store_words(p.id, p.mtime_ns, p.size, "", now)?;
            return Ok(Step::Unreadable { id: p.id });
        }
        Err(NotReady::Failed(why)) => return Ok(Step::Failed(format!("a copy of the picture could not be made: {why}"))),
    };
    let lines = read(ready.file());
    drop(ready);
    if cancelled() {
        return Ok(Step::Stopped);
    }
    let lines = match lines {
        Ok(lines) => lines,
        Err(ReadFailure::Unreadable(why)) => {
            tracing::debug!(file = %p.path.display(), error = %why, "The reader cannot read a picture");
            index.store_words(p.id, p.mtime_ns, p.size, "", now)?;
            return Ok(Step::Unreadable { id: p.id });
        }
        Err(ReadFailure::Crashed(why)) => {
            // A reader that stops on every picture says nothing about this one. Before a try is
            // counted against it, the reader is asked to read a picture that is known good: if it
            // cannot, the failure is the reader's, and nothing is kept. Asked each time, since a
            // reader can break between two pictures.
            let asked = probe(scratch).map_err(|e| format!("a copy for the probe could not be made: {e}"));
            let answered = match &asked {
                Ok(ready) => read(ready.file()),
                Err(e) => return Ok(Step::Failed(e.clone())),
            };
            drop(asked);
            if cancelled() {
                return Ok(Step::Stopped);
            }
            if let Err(ReadFailure::Crashed(w) | ReadFailure::Unavailable(w)) = answered {
                return Ok(Step::Failed(format!("the text reader cannot read anything: {w}")));
            }
            if tries.failed(p.id) >= MOST_TRIES {
                tracing::warn!(file = %p.path.display(), error = %why, "The reader failed twice on a picture: kept as unreadable");
                index.store_words(p.id, p.mtime_ns, p.size, "", now)?;
                tries.forget(p.id);
                return Ok(Step::Unreadable { id: p.id });
            }
            return Ok(Step::Crashed { id: p.id });
        }
        Err(ReadFailure::Unavailable(why)) => return Ok(Step::Failed(why)),
    };
    tries.forget(p.id);
    let body = gather(&lines);
    Ok(if index.store_words(p.id, p.mtime_ns, p.size, &body, now)? {
        Step::Read { id: p.id, body }
    } else {
        Step::Changed { id: p.id }
    })
}

#[cfg(test)]
mod tests;
