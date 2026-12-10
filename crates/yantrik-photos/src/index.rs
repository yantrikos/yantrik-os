//! The index: the pictures found, remembered in SQLite so the wall is there at once.
//!
//! Incremental: only a new or changed file (mtime, size) is read, and a file that is gone is
//! dropped. The index is derived data. One that cannot be opened (not a database, damaged, or
//! from a newer version) is moved aside and rebuilt, and that is logged; no picture is touched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};

use crate::scan::Found;
use crate::words::{source_words, Places};

/// Bump when the table changes; an index of another version is moved aside and rebuilt.
pub const SCHEMA_VERSION: i32 = 2;

/// The words read in pictures (version 2). `texts` says which picture was read, as which file
/// (its mtime and size), and when; the words themselves are only in `texts_fts`, an FTS5 table
/// whose rowid is the picture's id. A picture read with no words has a `texts` row and none in
/// `texts_fts`: it is read once, and not again until the file changes.
const TEXTS_SQL: &str = "
    CREATE TABLE IF NOT EXISTS texts (
        picture_id INTEGER PRIMARY KEY,
        mtime INTEGER NOT NULL,
        size INTEGER NOT NULL,
        read_at INTEGER NOT NULL
    );
    CREATE VIRTUAL TABLE IF NOT EXISTS texts_fts USING fts5(body, tokenize = 'unicode61 remove_diacritics 2');";

/// A picture as the index holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub id: u64,
    pub path: PathBuf,
    pub mtime_ns: i64,
    pub size: u64,
    /// 0 when the header could not be read (the tile is a square then).
    pub width: u32,
    pub height: u32,
    /// When it was taken (Unix seconds): EXIF, else the file's mtime.
    pub taken: i64,
    pub source: String,
    /// Whether a mind or an agent may be told this picture exists (`home_paths::may_read_file`).
    /// Not stored: the listing job works it out and keeps it here. False until it has.
    pub agent_ok: bool,
}

impl Picture {
    pub fn aspect(&self) -> f32 {
        if self.width > 0 && self.height > 0 {
            self.width as f32 / self.height as f32
        } else {
            1.0
        }
    }
}

/// What reading a file once gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    pub width: u32,
    pub height: u32,
    pub taken: Option<i64>,
    pub camera: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Synced {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

pub struct Index {
    db: Connection,
}

/// Why an index could not be opened: damaged (it is moved aside) or anything else (it is not).
enum OpenError {
    /// Not a database, corrupt, failed its check, or of another version.
    Unusable(String),
    /// Busy, an I/O error, no permission: the file may be fine and in use, so it is left alone.
    Other(rusqlite::Error),
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> OpenError {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        match &e {
            rusqlite::Error::SqliteFailure(f, _) if matches!(f.code, NotADatabase | DatabaseCorrupt) => OpenError::Unusable(e.to_string()),
            _ => OpenError::Other(e),
        }
    }
}

/// How long a second connection waits for a lock held by the first.
const BUSY: std::time::Duration = std::time::Duration::from_secs(5);

impl Index {
    /// Open the index at `path`. A file that is not a database, is corrupt, fails its check or is
    /// of another version is moved aside (logged) and a fresh one is made. Any other error (busy,
    /// an I/O error) is returned as it is: the file may be in use by another job and is not touched.
    pub fn open_or_rebuild(path: &Path) -> rusqlite::Result<Index> {
        Self::open_or_rebuild_waiting(path, BUSY)
    }

    fn open_or_rebuild_waiting(path: &Path, busy: std::time::Duration) -> rusqlite::Result<Index> {
        sweep_set_aside(path);
        match Self::open(path, busy) {
            Ok(i) => Ok(i),
            Err(OpenError::Other(e)) => Err(e),
            Err(OpenError::Unusable(why)) => {
                let aside = path.with_extension(format!(
                    "db.corrupt-{}",
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
                ));
                tracing::warn!(error = %why, from = %path.display(), to = %aside.display(), "The photo index could not be used: moved aside, and rebuilt");
                let _ = std::fs::rename(path, &aside);
                let _ = std::fs::remove_file(path.with_extension("db-wal"));
                let _ = std::fs::remove_file(path.with_extension("db-shm"));
                match Self::open(path, busy) {
                    Ok(i) => Ok(i),
                    Err(OpenError::Other(e)) => Err(e),
                    Err(OpenError::Unusable(why)) => Err(rusqlite::Error::InvalidParameterName(why)),
                }
            }
        }
    }

    fn open(path: &Path, busy: std::time::Duration) -> Result<Index, OpenError> {
        if let Some(dir) = path.parent() {
            crate::private::dir(dir);
        }
        crate::private::file(path);
        let db = Connection::open(path)?;
        db.busy_timeout(busy)?;
        // A file that is not a database fails here, on the first read.
        let version: i32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if !matches!(version, 0 | 1 | SCHEMA_VERSION) {
            return Err(OpenError::Unusable(format!("the index is version {version}, this is {SCHEMA_VERSION}")));
        }
        let ok: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(OpenError::Unusable(format!("the index is damaged: {ok}")));
        }
        db.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        if version == 1 {
            // Version 1 was the pictures alone: the words' tables are added, and nothing is lost.
            db.execute_batch(&format!("BEGIN IMMEDIATE; {TEXTS_SQL} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"))?;
        }
        if version == 0 {
            // A new index: the table and its version are made together, or not at all.
            db.execute_batch(&format!(
                "BEGIN IMMEDIATE;
                CREATE TABLE IF NOT EXISTS pictures (
                    id INTEGER PRIMARY KEY,
                    path TEXT NOT NULL UNIQUE,
                    mtime INTEGER NOT NULL,
                    size INTEGER NOT NULL,
                    width INTEGER NOT NULL,
                    height INTEGER NOT NULL,
                    taken INTEGER NOT NULL,
                    source TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS pictures_taken ON pictures (taken DESC, id DESC);
                {TEXTS_SQL}
                PRAGMA user_version = {SCHEMA_VERSION};
                COMMIT;"
            ))?;
        }
        Ok(Index { db })
    }

    /// Bring the index to what `found` lists. `read` is called only for a file that is new or
    /// whose mtime or size changed, and never while a transaction is open; a file that cannot be
    /// read is kept with no size. `cancel` is asked once per batch: when it is true the sync
    /// stops with what it has done (files not reached are not dropped from the index).
    pub fn sync(
        &mut self,
        found: &[Found],
        places: &Places,
        read: impl Fn(&Path) -> Read,
        cancel: impl Fn() -> bool,
    ) -> rusqlite::Result<Synced> {
        let now = chrono::Utc::now().timestamp();
        let mut known: HashMap<String, (i64, u64, i64)> = HashMap::new();
        {
            let mut q = self.db.prepare("SELECT path, mtime, size, taken FROM pictures")?;
            for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)))? {
                let (p, m, s, t) = row?;
                known.insert(p, (m, s as u64, t));
            }
        }
        let mut stats = Synced::default();
        let mut live = std::collections::HashSet::with_capacity(found.len());
        // Batches, so a long first read keeps what it has done if it is interrupted.
        for batch in found.chunks(500) {
            if cancel() {
                return Ok(stats);
            }
            // The files are read first, with no lock held: a slow disk never keeps a writer waiting.
            let mut todo = Vec::new();
            for f in batch {
                let key = f.path.to_string_lossy().to_string();
                live.insert(key.clone());
                if known.get(&key).is_some_and(|k| (k.0, k.1) == (f.mtime_ns, f.size)) {
                    continue;
                }
                if cancel() {
                    return Ok(stats);
                }
                let r = read(&f.path);
                let before = known.get(&key).map(|k| k.2);
                let taken = choose_taken(r.taken, f.mtime_ns / 1_000_000_000, before, now);
                let source = source_words(&f.path, &r.camera, places);
                todo.push((key, f, r, taken, source));
            }
            if todo.is_empty() {
                continue;
            }
            let tx = self.db.transaction()?;
            for (key, f, r, taken, source) in &todo {
                if known.contains_key(key) {
                    // The file is not the one that was read: its words are not its words now.
                    forget_words(&tx, "SELECT id FROM pictures WHERE path = ?1", params![key])?;
                }
                tx.execute(
                    "INSERT INTO pictures (path, mtime, size, width, height, taken, source) VALUES (?1,?2,?3,?4,?5,?6,?7)
                     ON CONFLICT(path) DO UPDATE SET mtime=?2, size=?3, width=?4, height=?5, taken=?6, source=?7",
                    params![key, f.mtime_ns, f.size as i64, r.width, r.height, taken, source],
                )?;
                if known.contains_key(key) {
                    stats.changed += 1;
                } else {
                    stats.added += 1;
                }
            }
            tx.commit()?;
        }
        let gone: Vec<&String> = known.keys().filter(|k| !live.contains(*k)).collect();
        if !gone.is_empty() {
            let tx = self.db.transaction()?;
            for g in &gone {
                forget_words(&tx, "SELECT id FROM pictures WHERE path = ?1", params![g])?;
                tx.execute("DELETE FROM pictures WHERE path = ?1", params![g])?;
            }
            tx.commit()?;
            stats.removed = gone.len();
        }
        Ok(stats)
    }

    /// Every picture, newest first.
    pub fn pictures(&self) -> rusqlite::Result<Vec<Picture>> {
        let mut q = self.db.prepare("SELECT id, path, mtime, size, width, height, taken, source FROM pictures ORDER BY taken DESC, id DESC")?;
        let rows = q.query_map([], row)?;
        rows.collect()
    }

    pub fn by_path(&self, path: &Path) -> rusqlite::Result<Option<Picture>> {
        let mut q = self.db.prepare("SELECT id, path, mtime, size, width, height, taken, source FROM pictures WHERE path = ?1")?;
        let mut rows = q.query_map(params![path.to_string_lossy()], row)?;
        rows.next().transpose()
    }

    pub fn by_id(&self, id: u64) -> rusqlite::Result<Option<Picture>> {
        let mut q = self.db.prepare("SELECT id, path, mtime, size, width, height, taken, source FROM pictures WHERE id = ?1")?;
        let mut rows = q.query_map(params![id as i64], row)?;
        rows.next().transpose()
    }

    /// The pictures whose words are not read yet (or were read of a file that has changed since),
    /// newest first, at most `limit`.
    pub fn unread(&self, limit: usize) -> rusqlite::Result<Vec<Picture>> {
        let mut q = self.db.prepare(&format!(
            "SELECT p.id, p.path, p.mtime, p.size, p.width, p.height, p.taken, p.source FROM pictures p
             WHERE {UNREAD} ORDER BY p.taken DESC, p.id DESC LIMIT ?1"
        ))?;
        let rows = q.query_map(params![limit as i64], row)?;
        rows.collect()
    }

    /// How many pictures are waiting to be read.
    pub fn unread_count(&self) -> rusqlite::Result<usize> {
        self.db.query_row(&format!("SELECT COUNT(*) FROM pictures p WHERE {UNREAD}"), [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }

    /// Keep what was read in a picture: `body` is its words (already cut to [`crate::texts::MOST_CHARS`]),
    /// empty for none. `mtime_ns` and `size` are of the file as it was when it was read: if the
    /// picture has changed since, nothing is kept and this says so (`false`), and it is read again.
    pub fn store_words(&mut self, id: u64, mtime_ns: i64, size: u64, body: &str, read_at: i64) -> rusqlite::Result<bool> {
        let tx = self.db.transaction()?;
        let same: Option<i64> = tx
            .query_row("SELECT 1 FROM pictures WHERE id = ?1 AND mtime = ?2 AND size = ?3", params![id as i64, mtime_ns, size as i64], |r| r.get(0))
            .ok();
        if same.is_none() {
            return Ok(false);
        }
        tx.execute("DELETE FROM texts_fts WHERE rowid = ?1", params![id as i64])?;
        if !body.is_empty() {
            tx.execute("INSERT INTO texts_fts (rowid, body) VALUES (?1, ?2)", params![id as i64, body])?;
        }
        tx.execute(
            "INSERT INTO texts (picture_id, mtime, size, read_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(picture_id) DO UPDATE SET mtime=?2, size=?3, read_at=?4",
            params![id as i64, mtime_ns, size as i64, read_at],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// The words read in a picture: `None` when it has not been read (or has changed since),
    /// `Some("")` when it was read and had none.
    pub fn words_of(&self, id: u64) -> rusqlite::Result<Option<String>> {
        let read: Option<i64> = self
            .db
            .query_row(
                "SELECT 1 FROM texts t JOIN pictures p ON p.id = t.picture_id WHERE t.picture_id = ?1 AND t.mtime = p.mtime AND t.size = p.size",
                params![id as i64],
                |r| r.get(0),
            )
            .ok();
        if read.is_none() {
            return Ok(None);
        }
        let body: Option<String> = self.db.query_row("SELECT body FROM texts_fts WHERE rowid = ?1", params![id as i64], |r| r.get(0)).ok();
        Ok(Some(body.unwrap_or_default()))
    }

    /// For each of `terms` (lower case, as typed), the pictures that have a word it begins:
    /// "pum" finds "pump". One set per term, in the order given; the caller decides what a picture
    /// needs of them. Only pictures whose words are current are in a set.
    pub fn word_hits(&self, terms: &[String], cancelled: &dyn Fn() -> bool) -> rusqlite::Result<Vec<std::collections::HashSet<u64>>> {
        let mut q = self.db.prepare(
            "SELECT f.rowid FROM texts_fts f JOIN texts t ON t.picture_id = f.rowid JOIN pictures p ON p.id = t.picture_id
             WHERE texts_fts MATCH ?1 AND t.mtime = p.mtime AND t.size = p.size",
        )?;
        let mut out = Vec::with_capacity(terms.len());
        for term in terms {
            let mut ids = std::collections::HashSet::new();
            // A lookup that is no longer wanted stops between words.
            if cancelled() {
                out.push(ids);
                continue;
            }
            if let Some(m) = fts_prefix(term) {
                for id in q.query_map(params![m], |r| r.get::<_, i64>(0))? {
                    ids.insert(id? as u64);
                }
            }
            out.push(ids);
        }
        Ok(out)
    }

    pub fn count(&self) -> rusqlite::Result<usize> {
        self.db.query_row("SELECT COUNT(*) FROM pictures", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }
}

/// Remove the indexes an earlier open moved aside (`library.db.corrupt-<time>`): each holds what
/// was read from the person's pictures, and nothing else would ever delete it. One moved aside by
/// this open is swept by the next.
fn sweep_set_aside(path: &Path) {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().map(|n| n.to_string_lossy().to_string())) else { return };
    let prefix = format!("{name}.corrupt-");
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let removed = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count();
    if removed > 0 {
        tracing::info!(removed, "Old photo indexes that had been moved aside were removed: they held words read from pictures");
    }
}

/// A picture whose words are not read: no `texts` row for the file as it is now.
const UNREAD: &str = "NOT EXISTS (SELECT 1 FROM texts t WHERE t.picture_id = p.id AND t.mtime = p.mtime AND t.size = p.size)";

/// Drop the words of the picture the query names (by id), in the transaction that changes it.
fn forget_words(tx: &rusqlite::Transaction<'_>, which: &str, args: impl rusqlite::Params) -> rusqlite::Result<()> {
    let id: Option<i64> = tx.query_row(which, args, |r| r.get(0)).ok();
    if let Some(id) = id {
        tx.execute("DELETE FROM texts_fts WHERE rowid = ?1", params![id])?;
        tx.execute("DELETE FROM texts WHERE picture_id = ?1", params![id])?;
    }
    Ok(())
}

/// What FTS5 is asked for a typed word: that word as a phrase, as a prefix. Quotes in it are
/// doubled, so nothing a person types is an FTS operator. `None` for a word with nothing in it.
pub fn fts_prefix(term: &str) -> Option<String> {
    let term = term.trim();
    (!term.is_empty()).then(|| format!("\"{}\"*", term.replace('"', "\"\"")))
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Picture> {
    Ok(Picture {
        id: r.get::<_, i64>(0)? as u64,
        path: PathBuf::from(r.get::<_, String>(1)?),
        mtime_ns: r.get(2)?,
        size: r.get::<_, i64>(3)? as u64,
        width: r.get::<_, i64>(4)? as u32,
        height: r.get::<_, i64>(5)? as u32,
        taken: r.get(6)?,
        source: r.get(7)?,
        agent_ok: false,
    })
}

/// The earliest file time that is believed: a time before this (an archive's 0, a copy that lost
/// its time) says nothing about when the picture was taken.
const FIRST_BELIEVED: i64 = 631_152_000; // 1990-01-01
/// How far past now an EXIF date may be before it is not believed.
const FUTURE_SLACK: i64 = 86_400;

/// When a picture was taken, as the wall sorts it: the EXIF date unless it is more than a day in
/// the future; else the file's time unless it is before 1990; else when it was taken before (the
/// time the library first saw it), else now. The wall's order and the river both use this one.
pub fn choose_taken(exif: Option<i64>, file_time: i64, before: Option<i64>, now: i64) -> i64 {
    if let Some(t) = exif.filter(|t| *t <= now + FUTURE_SLACK) {
        return t;
    }
    if file_time >= FIRST_BELIEVED {
        return file_time;
    }
    before.unwrap_or(now)
}

/// Read a picture's header (its size) and its EXIF once: the `read` for [`Index::sync`].
///
/// The file is opened the way the thumbnail maker opens one (a regular file, no blocking on a
/// FIFO), and everything is read from that one descriptor. A file over the thumbnail maker's
/// source cap is not read for EXIF (a TIFF-like file is read whole), and keeps its file time.
pub fn read_file(path: &Path) -> Read {
    let Ok(file) = yantrik_bench::thumbs::open_regular(path) else { return Read::default() };
    let len = file.metadata().map_or(u64::MAX, |m| m.len());
    let (width, height) = file
        .try_clone()
        .ok()
        .and_then(|f| image::ImageReader::new(std::io::BufReader::new(f)).with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .unwrap_or((0, 0));
    if len > yantrik_bench::thumbs::MAX_SOURCE_BYTES {
        return Read { width, height, taken: None, camera: String::new() };
    }
    use std::io::Seek as _;
    let mut file = file;
    let _ = file.rewind();
    let info = yantrik_image_core::read_info_from(path, &file);
    Read { width, height, taken: exif_time(&info.date_taken), camera: info.camera }
}

/// EXIF's time ("2026-12-10 14:02:03" as the reader shows it, or "2026:12:10 14:02:03"), as
/// local time on this machine, in Unix seconds.
pub fn exif_time(text: &str) -> Option<i64> {
    use chrono::{Datelike, Local, NaiveDateTime, TimeZone};
    let t = text.trim();
    let naive = NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S").or_else(|_| NaiveDateTime::parse_from_str(t, "%Y:%m:%d %H:%M:%S")).ok()?;
    let ts = Local.from_local_datetime(&naive).earliest()?.timestamp();
    // A camera with no clock set says 1 Jan 2000 or 0000: that is no time at all.
    let unset = naive.year() < 1990 || (naive.year() == 2000 && naive.month() == 1 && naive.day() == 1);
    (!unset).then_some(ts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn found(p: &str, m: i64, s: u64) -> Found {
        Found { path: PathBuf::from(p), mtime_ns: (m + 1_000_000_000) * 1_000_000_000, size: s }
    }

    fn rd(w: u32) -> impl Fn(&Path) -> Read {
        move |_| Read { width: w, height: 100, taken: None, camera: String::new() }
    }

    #[test]
    fn add_change_and_delete_read_only_what_moved() {
        let t = tempfile::tempdir().unwrap();
        let mut ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
        let places = Places::default();
        let reads = Cell::new(0);
        let counting = |w: u32| {
            let reads = &reads;
            move |_: &Path| {
                reads.set(reads.get() + 1);
                Read { width: w, height: 100, taken: None, camera: String::new() }
            }
        };
        let s = ix.sync(&[found("/p/a.png", 10, 1), found("/p/b.png", 20, 2)], &places, counting(200), || false).unwrap();
        assert_eq!(s, Synced { added: 2, changed: 0, removed: 0 });
        assert_eq!(reads.get(), 2);
        // Nothing moved: nothing is read.
        let s = ix.sync(&[found("/p/a.png", 10, 1), found("/p/b.png", 20, 2)], &places, counting(200), || false).unwrap();
        assert_eq!(s, Synced::default());
        assert_eq!(reads.get(), 2);
        // b changed in mtime, a is gone, c is new.
        let s = ix.sync(&[found("/p/b.png", 21, 2), found("/p/c.png", 5, 3)], &places, counting(300), || false).unwrap();
        assert_eq!(s, Synced { added: 1, changed: 1, removed: 1 });
        assert_eq!(reads.get(), 4);
        let all = ix.pictures().unwrap();
        let names: Vec<_> = all.iter().map(|p| p.path.display().to_string()).collect();
        assert_eq!(names, ["/p/b.png", "/p/c.png"], "newest first (taken from the mtime)");
        assert_eq!(all[0].width, 300);
        assert_eq!(all[0].taken, 1_000_000_021);
        assert_eq!(ix.count().unwrap(), 2);
        // A size change alone is a change too.
        let s = ix.sync(&[found("/p/b.png", 21, 9), found("/p/c.png", 5, 3)], &places, rd(1), || false).unwrap();
        assert_eq!(s.changed, 1);
        // The same file keeps its id.
        let id = ix.by_path(Path::new("/p/c.png")).unwrap().unwrap().id;
        assert_eq!(ix.by_id(id).unwrap().unwrap().path, PathBuf::from("/p/c.png"));
    }

    #[test]
    fn it_remembers_across_opens_and_says_where_a_picture_came_from() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("d/library.db");
        let places = Places { downloads: vec![PathBuf::from("/h/Downloads")], studio: vec![] };
        {
            let mut ix = Index::open_or_rebuild(&db).unwrap();
            ix.sync(&[found("/h/Downloads/x.png", 1, 1)], &places, rd(10), || false).unwrap();
        }
        let ix = Index::open_or_rebuild(&db).unwrap();
        let p = &ix.pictures().unwrap()[0];
        assert_eq!(p.source, "From Downloads");
        assert!((p.aspect() - 0.1).abs() < 1e-6);
    }

    #[test]
    fn an_index_that_is_not_a_database_is_moved_aside_and_rebuilt() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("library.db");
        std::fs::write(&db, b"this is not sqlite at all, it is some other file's bytes ...........................").unwrap();
        let mut ix = Index::open_or_rebuild(&db).unwrap();
        assert_eq!(ix.count().unwrap(), 0);
        ix.sync(&[found("/p/a.png", 1, 1)], &Places::default(), rd(1), || false).unwrap();
        let aside: Vec<_> = std::fs::read_dir(t.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains("corrupt")).collect();
        assert_eq!(aside.len(), 1, "the old file is kept, not deleted: {aside:?}");
        assert_eq!(ix.count().unwrap(), 1);
    }

    #[test]
    fn an_index_from_another_version_is_rebuilt() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("library.db");
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch("CREATE TABLE pictures (x); PRAGMA user_version = 99;").unwrap();
        }
        let ix = Index::open_or_rebuild(&db).unwrap();
        assert_eq!(ix.count().unwrap(), 0);
        assert!(std::fs::read_dir(t.path()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("corrupt")));
    }

    #[test]
    fn exif_times() {
        assert!(exif_time("2026-12-10 14:02:03").is_some());
        assert_eq!(exif_time("2026-12-10 14:02:03"), exif_time("2026:12:10 14:02:03"));
        assert_eq!(exif_time("0000:00:00 00:00:00"), None);
        assert_eq!(exif_time("2000-01-01 00:00:00"), None, "a clock that was never set");
        assert_eq!(exif_time(""), None);
    }

    #[test]
    fn a_real_file_is_read_for_its_size() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("a.png");
        image::RgbaImage::new(30, 20).save(&f).unwrap();
        let r = read_file(&f);
        assert_eq!((r.width, r.height, r.taken), (30, 20, None));
        std::fs::write(t.path().join("b.png"), b"junk").unwrap();
        assert_eq!(read_file(&t.path().join("b.png")).width, 0);
    }

    #[test]
    fn a_busy_index_is_not_moved_aside() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("library.db");
        {
            // A database that is not set up yet, held by a writer: the second open is busy.
            let c = Connection::open(&db).unwrap();
            c.execute_batch("CREATE TABLE other (x);").unwrap();
        }
        let holder = Connection::open(&db).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        let err = Index::open_or_rebuild_waiting(&db, std::time::Duration::from_millis(50)).err().expect("busy is an error");
        assert!(matches!(err, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DatabaseBusy), "{err:?}");
        holder.execute_batch("ROLLBACK;").unwrap();
        let names: Vec<_> = std::fs::read_dir(t.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert!(!names.iter().any(|n| n.contains("corrupt")), "{names:?}");
        // And the table the holder knew is still there.
        assert_eq!(holder.query_row("SELECT COUNT(*) FROM other", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn the_version_is_written_with_the_table_and_the_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("data/library.db");
        drop(Index::open_or_rebuild(&db).unwrap());
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&db), 0o600);
        assert_eq!(mode(db.parent().unwrap()), 0o700);
        let c = Connection::open(&db).unwrap();
        assert_eq!(c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0)).unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn a_fifo_is_not_waited_for_and_a_file_over_the_cap_gives_no_exif() {
        let t = tempfile::tempdir().unwrap();
        let fifo = t.path().join("pipe.png");
        let c = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        // Nothing writes to it: a plain open would block for ever.
        assert_eq!(read_file(&fifo), Read::default());
        // A real picture padded past the cap: its size is read, its EXIF is not, and it is quick.
        let big = t.path().join("big.png");
        image::RgbaImage::new(7, 5).save(&big).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&big).unwrap();
        f.set_len(yantrik_bench::thumbs::MAX_SOURCE_BYTES + 1).unwrap();
        let r = read_file(&big);
        assert_eq!((r.width, r.height, r.taken), (7, 5, None));
    }

    #[test]
    fn when_a_picture_was_taken() {
        let now = 1_800_000_000;
        // The camera's date, unless it is in the future.
        assert_eq!(choose_taken(Some(1_700_000_000), 1_650_000_000, None, now), 1_700_000_000);
        assert_eq!(choose_taken(Some(now + 3 * 86_400), 1_650_000_000, None, now), 1_650_000_000);
        assert_eq!(choose_taken(Some(now + 3600), 1_650_000_000, None, now), now + 3600, "within a day is believed");
        // A file time before 1990 is not known: the time the library first saw the picture.
        assert_eq!(choose_taken(None, 0, None, now), now);
        assert_eq!(choose_taken(None, 0, Some(1_750_000_000), now), 1_750_000_000);
        assert_eq!(choose_taken(None, 1_650_000_000, Some(5), now), 1_650_000_000);
    }

    #[test]
    fn a_cancelled_sync_stops_and_keeps_what_it_has() {
        let t = tempfile::tempdir().unwrap();
        let mut ix = Index::open_or_rebuild(&t.path().join("library.db")).unwrap();
        let files: Vec<Found> = (0..1200).map(|i| found(&format!("/p/{i}.png"), 10 + i, 1)).collect();
        let batches = Cell::new(0);
        let s = ix.sync(&files, &Places::default(), rd(1), || {
            batches.set(batches.get() + 1);
            batches.get() > 3 // let a little through, then cancel
        });
        assert!(s.unwrap().added < 1200);
        assert!(ix.count().unwrap() < 1200);
    }
}
