//! The library's work on disk. Every function here blocks on files or a decoder, so each is
//! called from a job, never from the UI thread.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{Rgba8Pixel, SharedPixelBuffer};
use yantrik_app::jobs::Cancel;
use yantrik_photos::index::{read_file, Index};
use yantrik_photos::{texts, words};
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
    // Copies a killed process left behind: nothing is reading yet, so none is in use.
    texts::sweep(&places.scratch);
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
    // Stopped part way: the result is dropped, so the whole index is not read for it.
    if cancel.is_set() {
        return Err("the listing was stopped".into());
    }
    tracing::info!(added = stats.added, changed = stats.changed, removed = stats.removed, capped = found.capped, "The photo library was brought up to date");
    let mut pics = index.pictures().map_err(|e| e.to_string())?;
    mark_agent_ok(&mut pics, cancel);
    Ok((pics, found.capped))
}

/// The back's 640 px picture, whether an agent may be shown the file, and the words read in it.
pub fn preview(places: &Places, id: u64, path: &Path) -> (Option<Pixels>, Result<(), String>, Option<String>) {
    let verdict = crate::agent_rule::verdict(path);
    let pixels = match yantrik_photos::thumbs::preview(&places.thumbs, path) {
        Ok(t) => Some(Pixels(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&t.rgba, t.width, t.height))),
        Err(e) => {
            tracing::debug!(file = %path.display(), error = %e, "No preview for this picture");
            None
        }
    };
    (pixels, verdict, words_of(places, id))
}

/// How long the reader is given for one picture. A cold read is seconds (nine on an old machine);
/// this is far past that, and a reader that passes it is ended.
const ONE_PICTURE: Duration = Duration::from_secs(60);
/// How long one job reads for before it reports (so the foot of the wall counts down, and a
/// replaced or cancelled job is noticed between pictures, not after a thousand).
const ONE_JOB: Duration = Duration::from_secs(4);
/// On battery, nothing is read below this much charge, in percent.
pub const LOW_BATTERY: u32 = 20;

/// Why a reading job came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Time to report; more is waiting.
    More,
    /// Nothing is waiting any more.
    Done,
    /// The reader failed on the next picture: nothing was kept for it.
    Failed(String),
    /// On battery, and under [`LOW_BATTERY`].
    LowBattery,
    /// There is no text reader on this machine.
    NoReader,
    /// The job was asked to stop.
    Stopped,
}

/// What one reading job did: the pictures it read (and their words, empty for none) and how many
/// still wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub read: Vec<(u64, String)>,
    pub left: usize,
    pub end: End,
}

/// The text reader this library uses: the one a test names, else `yantrik-ocr` where it is.
pub fn reader_for(places: &Places) -> Option<Arc<yantrik_ocr_client::Client>> {
    let client = match &places.reader {
        Some(program) => yantrik_ocr_client::Client::of_program(program, &[]),
        None => yantrik_ocr_client::Client::find()?,
    };
    // Nobody is waiting for these words: the reader goes politely.
    Some(Arc::new(client.at_low_priority()))
}

/// How many pictures wait to have their words read.
pub fn unread_count(places: &Places) -> usize {
    Index::open_or_rebuild(&places.db).and_then(|ix| ix.unread_count()).unwrap_or(0)
}

/// Read pictures, newest first, one at a time, until [`ONE_JOB`] has passed (always at least one),
/// nothing is left, the reader fails, the battery is low or `cancel` is set.
pub fn read_words(places: &Places, client: &yantrik_ocr_client::Client, tries: &texts::Tries, cancel: &Cancel, power: &Path) -> Reading {
    let mut out = Reading { read: Vec::new(), left: 0, end: End::More };
    let mut index = match Index::open_or_rebuild(&places.db) {
        Ok(index) => index,
        Err(e) => {
            out.end = End::Failed(e.to_string());
            return out;
        }
    };
    let began = Instant::now();
    loop {
        out.left = index.unread_count().unwrap_or(0);
        if cancel.is_set() {
            out.end = End::Stopped;
            return out;
        }
        if on_low_battery(power) {
            out.end = End::LowBattery;
            return out;
        }
        if !out.read.is_empty() && began.elapsed() >= ONE_JOB {
            return out;
        }
        let read = |file: &Path| {
            client.read(file, ONE_PICTURE).map(|lines| lines.into_iter().map(|l| l.text).collect()).map_err(|e| match e {
                yantrik_ocr_client::ReadError::Unreadable(w) => texts::ReadFailure::Unreadable(w),
                yantrik_ocr_client::ReadError::Failed(w) => texts::ReadFailure::Crashed(w),
                yantrik_ocr_client::ReadError::Unavailable(w) => texts::ReadFailure::Unavailable(w),
            })
        };
        match texts::step(&mut index, &read, &places.scratch, chrono::Utc::now().timestamp(), tries, &|| cancel.is_set()) {
            Ok(texts::Step::Done) => {
                out.end = End::Done;
                return out;
            }
            Ok(texts::Step::Read { id, body }) => out.read.push((id, body)),
            Ok(texts::Step::Unreadable { id }) => out.read.push((id, String::new())),
            // Changed under the reader, or the reader stopped on it once: the loop asks again.
            Ok(texts::Step::Changed { .. } | texts::Step::Crashed { .. }) => {}
            Ok(texts::Step::Stopped) => {
                out.end = End::Stopped;
                return out;
            }
            Ok(texts::Step::Failed(why)) => {
                out.end = End::Failed(why);
                return out;
            }
            Err(e) => {
                out.end = End::Failed(e.to_string());
                return out;
            }
        }
    }
}

/// Where the kernel lists the power supplies.
pub const POWER_SUPPLY: &str = "/sys/class/power_supply";

/// Whether the machine is running on its batteries and they hold under [`LOW_BATTERY`] percent
/// between them: the sum of `energy_now` over the sum of `energy_full`, or, for batteries that do
/// not say it, the mean of their `capacity`. One low battery beside a full one is not low. A
/// machine with no battery (a desktop, a virtual machine), or one on mains, is not.
pub fn on_low_battery(root: &Path) -> bool {
    let Ok(dir) = std::fs::read_dir(root) else { return false };
    let (mut discharging, mut now, mut full) = (false, 0u64, 0u64);
    let (mut capacity_sum, mut capacity_n) = (0u64, 0u64);
    let mut all_energy = true;
    let mut batteries = 0;
    for supply in dir.flatten() {
        let path = supply.path();
        let read = |name: &str| std::fs::read_to_string(path.join(name)).ok().map(|t| t.trim().to_string());
        let number = |name: &str| read(name).and_then(|t| t.parse::<u64>().ok());
        if read("type").as_deref() != Some("Battery") {
            continue;
        }
        batteries += 1;
        discharging |= read("status").as_deref() == Some("Discharging");
        match (number("energy_now"), number("energy_full").filter(|f| *f > 0)) {
            (Some(n), Some(f)) => {
                now += n;
                full += f;
            }
            _ => all_energy = false,
        }
        if let Some(c) = number("capacity") {
            capacity_sum += c.min(100);
            capacity_n += 1;
        }
    }
    if batteries == 0 || !discharging {
        return false;
    }
    if all_energy && full > 0 {
        return now * 100 < full * u64::from(LOW_BATTERY);
    }
    capacity_n > 0 && capacity_sum < capacity_n * u64::from(LOW_BATTERY)
}

/// For each word of a question, the pictures that have it among the words read in them.
pub fn word_hits(places: &Places, terms: &[String], cancel: &Cancel) -> Vec<HashSet<u64>> {
    match Index::open_or_rebuild(&places.db).and_then(|ix| ix.word_hits(terms, &|| cancel.is_set())) {
        Ok(sets) => sets,
        Err(e) => {
            tracing::warn!(error = %e, "The words in pictures could not be searched");
            vec![HashSet::new(); terms.len()]
        }
    }
}

/// The words read in a picture: `None` when it has not been read.
pub fn words_of(places: &Places, id: u64) -> Option<String> {
    Index::open_or_rebuild(&places.db).ok()?.words_of(id).ok().flatten()
}
