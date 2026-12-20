use super::*;
use rusqlite::ErrorCode;

/// Only a positive corruption diagnosis permits setting a database aside.
#[derive(Debug)]
pub enum OpenError {
    Damaged(RunError),
    Newer(RunError),
    Migration(RunError),
    Unavailable(RunError),
}

impl From<rusqlite::Error> for OpenError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Self::Damaged(error.into()),
            Some(ErrorCode::Unknown | ErrorCode::SchemaChanged | ErrorCode::ConstraintViolation) | None => {
                Self::Migration(error.into())
            }
            _ => Self::Unavailable(error.into()),
        }
    }
}

impl From<OpenError> for RunError {
    fn from(e: OpenError) -> Self {
        match e {
            OpenError::Newer(e) | OpenError::Damaged(e) | OpenError::Migration(e) | OpenError::Unavailable(e) => e,
        }
    }
}

impl RunStore {
    /// Open (or create) the store at `path`. The parent directory must exist.
    pub fn open(path: &Path) -> Result<RunStore, RunError> {
        Self::open_checked(path).map_err(Into::into)
    }

    /// Keep SQLite's failure class for the shell's recovery decision.
    pub fn open_checked(path: &Path) -> Result<RunStore, OpenError> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(db)
    }

    /// A store that lives only as long as this value; for tests and hosts with nowhere to write.
    pub fn in_memory() -> Result<RunStore, RunError> {
        Self::init(Connection::open_in_memory()?).map_err(Into::into)
    }

    fn init(mut db: Connection) -> Result<RunStore, OpenError> {
        db.pragma_update(None, "foreign_keys", "ON")?;
        // One transaction for the whole upgrade: a failure leaves the file as it was.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        records::check_version(&tx)?;
        tx.execute_batch(SCHEMA)?;
        // A store made before these columns: its answers count as typed and as quoting nothing,
        // and its erasures as erasures.
        for (table, column, kind) in [
            ("requests", "by_option", "INTEGER NOT NULL DEFAULT 0"),
            ("requests", "quoted", "TEXT"),
            ("redactions", "used_up", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            let has = tx
                .prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name = '{column}'"))?
                .exists([])?;
            if !has {
                tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
            }
        }
        records::migrate(&tx)?;
        tx.commit()?;
        Ok(RunStore { db: Mutex::new(db) })
    }
}
