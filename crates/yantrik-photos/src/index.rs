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
pub const SCHEMA_VERSION: i32 = 1;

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

impl Index {
    /// Open the index at `path`; a file that cannot be used is moved aside (logged) and a fresh
    /// one is made. Only fails when even a fresh one cannot be made.
    pub fn open_or_rebuild(path: &Path) -> rusqlite::Result<Index> {
        match Self::open(path) {
            Ok(i) => Ok(i),
            Err(e) => {
                let aside = path.with_extension(format!(
                    "db.corrupt-{}",
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
                ));
                tracing::warn!(error = %e, from = %path.display(), to = %aside.display(), "The photo index could not be opened: moved aside, and rebuilt");
                let _ = std::fs::rename(path, &aside);
                let _ = std::fs::remove_file(path.with_extension("db-wal"));
                let _ = std::fs::remove_file(path.with_extension("db-shm"));
                Self::open(path)
            }
        }
    }

    fn open(path: &Path) -> rusqlite::Result<Index> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = Connection::open(path)?;
        // A file that is not a database fails here, on the first read.
        let version: i32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION || (version != 0 && version != SCHEMA_VERSION) {
            return Err(rusqlite::Error::InvalidParameterName(format!("the index is version {version}, this is {SCHEMA_VERSION}")));
        }
        let ok: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(rusqlite::Error::InvalidParameterName(format!("the index is damaged: {ok}")));
        }
        db.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS pictures (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                mtime INTEGER NOT NULL,
                size INTEGER NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                taken INTEGER NOT NULL,
                source TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS pictures_taken ON pictures (taken DESC, id DESC);",
        )?;
        db.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}"))?;
        Ok(Index { db })
    }

    /// Bring the index to what `found` lists. `read` is called only for a file that is new or
    /// whose mtime or size changed; a file that cannot be read is kept with no size, taken at its mtime.
    pub fn sync(&mut self, found: &[Found], places: &Places, read: impl Fn(&Path) -> Read) -> rusqlite::Result<Synced> {
        let mut known: HashMap<String, (i64, u64)> = HashMap::new();
        {
            let mut q = self.db.prepare("SELECT path, mtime, size FROM pictures")?;
            for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
                let (p, m, s) = row?;
                known.insert(p, (m, s as u64));
            }
        }
        let mut stats = Synced::default();
        let mut live = std::collections::HashSet::with_capacity(found.len());
        // Batches, so a long first read keeps what it has done if it is interrupted.
        for batch in found.chunks(500) {
            let tx = self.db.transaction()?;
            for f in batch {
                let key = f.path.to_string_lossy().to_string();
                let same = known.get(&key) == Some(&(f.mtime_ns, f.size));
                live.insert(key.clone());
                if same {
                    continue;
                }
                let r = read(&f.path);
                let taken = r.taken.unwrap_or(f.mtime_ns / 1_000_000_000);
                let source = source_words(&f.path, &r.camera, places);
                tx.execute(
                    "INSERT INTO pictures (path, mtime, size, width, height, taken, source) VALUES (?1,?2,?3,?4,?5,?6,?7)
                     ON CONFLICT(path) DO UPDATE SET mtime=?2, size=?3, width=?4, height=?5, taken=?6, source=?7",
                    params![key, f.mtime_ns, f.size as i64, r.width, r.height, taken, source],
                )?;
                if known.contains_key(&key) {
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

    pub fn count(&self) -> rusqlite::Result<usize> {
        self.db.query_row("SELECT COUNT(*) FROM pictures", [], |r| r.get::<_, i64>(0)).map(|n| n as usize)
    }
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
    })
}

/// Read a picture's header (its size) and its EXIF once: the `read` for [`Index::sync`].
pub fn read_file(path: &Path) -> Read {
    let (width, height) = image::ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
        .and_then(|r| r.into_dimensions().ok())
        .unwrap_or((0, 0));
    let info = yantrik_image_core::read_info(path);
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
        Found { path: PathBuf::from(p), mtime_ns: m * 1_000_000_000, size: s }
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
        let s = ix.sync(&[found("/p/a.png", 10, 1), found("/p/b.png", 20, 2)], &places, counting(200)).unwrap();
        assert_eq!(s, Synced { added: 2, changed: 0, removed: 0 });
        assert_eq!(reads.get(), 2);
        // Nothing moved: nothing is read.
        let s = ix.sync(&[found("/p/a.png", 10, 1), found("/p/b.png", 20, 2)], &places, counting(200)).unwrap();
        assert_eq!(s, Synced::default());
        assert_eq!(reads.get(), 2);
        // b changed in mtime, a is gone, c is new.
        let s = ix.sync(&[found("/p/b.png", 21, 2), found("/p/c.png", 5, 3)], &places, counting(300)).unwrap();
        assert_eq!(s, Synced { added: 1, changed: 1, removed: 1 });
        assert_eq!(reads.get(), 4);
        let all = ix.pictures().unwrap();
        let names: Vec<_> = all.iter().map(|p| p.path.display().to_string()).collect();
        assert_eq!(names, ["/p/b.png", "/p/c.png"], "newest first (taken from the mtime)");
        assert_eq!(all[0].width, 300);
        assert_eq!(all[0].taken, 21);
        assert_eq!(ix.count().unwrap(), 2);
        // A size change alone is a change too.
        let s = ix.sync(&[found("/p/b.png", 21, 9), found("/p/c.png", 5, 3)], &places, rd(1)).unwrap();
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
            ix.sync(&[found("/h/Downloads/x.png", 1, 1)], &places, rd(10)).unwrap();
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
        ix.sync(&[found("/p/a.png", 1, 1)], &Places::default(), rd(1)).unwrap();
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
}
