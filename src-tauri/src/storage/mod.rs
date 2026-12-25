pub mod directories;
pub mod embeddings;
pub mod exclusions;
pub mod files;
pub mod fts;
pub mod lex;
pub mod model_registry;
pub mod queries;
pub mod recovery;
pub mod schema;
pub mod settings;
pub mod topics;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::dto::Settings;
use crate::error::{AppError, ErrorCode};
use crate::search::lexical::index::LexicalIndex;

const READER_POOL_MAX: usize = 4;

struct PooledReader<'a> {
    pool: &'a Mutex<Vec<Connection>>,
    conn: Option<Connection>,
}

impl<'a> PooledReader<'a> {
    fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("reader connection present")
    }
}

impl Drop for PooledReader<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if let Ok(mut guard) = self.pool.lock() {
                if guard.len() < READER_POOL_MAX {
                    guard.push(conn);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct Storage {
    writer: Arc<Mutex<Connection>>,
    readers: Arc<Mutex<Vec<Connection>>>,
    write_gen: Arc<AtomicU64>,
    lexical_cache: Arc<RwLock<Option<Arc<LexicalIndex>>>>,
    db_path: Option<PathBuf>,
    backup_path: Option<PathBuf>,
    backup_lock: Arc<Mutex<()>>,
    fail_backup_write_for_test: Arc<AtomicBool>,
    abort_before_backup_for_test: Arc<AtomicBool>,
}

impl Storage {
    pub fn open(path: &Path) -> Result<Self, AppError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut conn = Connection::open(path)?;
        schema::configure_connection(&conn, false)?;
        schema::migrate(&mut conn, Some(path))?;

        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            readers: Arc::new(Mutex::new(Vec::with_capacity(READER_POOL_MAX))),
            write_gen: Arc::new(AtomicU64::new(1)),
            lexical_cache: Arc::new(RwLock::new(None)),
            db_path: Some(path.to_path_buf()),
            backup_path: None,
            backup_lock: Arc::new(Mutex::new(())),
            fail_backup_write_for_test: Arc::new(AtomicBool::new(false)),
            abort_before_backup_for_test: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn open_in_memory() -> Result<Self, AppError> {
        let mut conn = Connection::open_in_memory()?;
        schema::configure_connection(&conn, false)?;
        schema::migrate(&mut conn, None)?;

        Ok(Self {
            writer: Arc::new(Mutex::new(conn)),
            readers: Arc::new(Mutex::new(Vec::new())),
            write_gen: Arc::new(AtomicU64::new(1)),
            lexical_cache: Arc::new(RwLock::new(None)),
            db_path: None,
            backup_path: None,
            backup_lock: Arc::new(Mutex::new(())),
            fail_backup_write_for_test: Arc::new(AtomicBool::new(false)),
            abort_before_backup_for_test: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn with_backup_path(mut self, backup_path: impl Into<PathBuf>) -> Self {
        self.backup_path = Some(backup_path.into());
        self
    }

    pub fn set_backup_path(&mut self, backup_path: impl Into<PathBuf>) {
        self.backup_path = Some(backup_path.into());
    }

    pub fn backup_path(&self) -> Option<&Path> {
        self.backup_path.as_deref()
    }

    pub fn lock_backup(&self) -> Result<MutexGuard<'_, ()>, AppError> {
        self.backup_lock
            .lock()
            .map_err(|_| AppError::internal("Backup mutex poisoned"))
    }

    pub fn set_fail_backup_write_for_test(&self, fail: bool) {
        self.fail_backup_write_for_test
            .store(fail, Ordering::SeqCst);
    }

    pub fn should_fail_backup_write_for_test(&self) -> bool {
        self.fail_backup_write_for_test.load(Ordering::SeqCst)
    }

    pub fn set_abort_before_backup_for_test(&self, abort: bool) {
        self.abort_before_backup_for_test
            .store(abort, Ordering::SeqCst);
    }

    pub fn should_abort_before_backup_for_test(&self) -> bool {
        self.abort_before_backup_for_test.load(Ordering::SeqCst)
    }

    /// Serializes a configuration mutation with pre-write `.stale` persistence and atomic backup refresh.
    pub fn mutate_with_backup_guard<T, F>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce() -> Result<T, AppError>,
    {
        let Some(ref backup_path) = self.backup_path else {
            return f();
        };
        let _guard = self.lock_backup()?;
        let stale_existed_before = crate::backup_stale_marker_path(backup_path).exists();
        crate::write_backup_stale_marker_synced(backup_path)?;
        match f() {
            Ok(val) => {
                if self.should_abort_before_backup_for_test() {
                    return Err(AppError::internal(
                        "Simulated interruption after DB commit before backup refresh",
                    ));
                }
                crate::backup_user_config_locked(self, backup_path)?;
                Ok(val)
            }
            Err(db_err) => {
                if !stale_existed_before && !self.should_abort_before_backup_for_test() {
                    let _ = crate::backup_user_config_locked(self, backup_path);
                }
                Err(db_err)
            }
        }
    }

    pub fn refresh_config_backup(&self) -> Result<(), AppError> {
        if let Some(ref backup_path) = self.backup_path {
            crate::backup_user_config(self, backup_path)?;
        }
        Ok(())
    }

    /// Drops all idle pooled reader connections (e.g. before WAL TRUNCATE checkpoint on shutdown).
    pub fn clear_reader_pool(&self) {
        if let Ok(mut guard) = self.readers.lock() {
            guard.clear();
        }
    }

    /// Opens an independent read-only connection for concurrent WAL reads.
    pub fn open_reader(&self) -> Result<Connection, AppError> {
        let Some(ref path) = self.db_path else {
            return Err(AppError::internal(
                "In-memory database does not support separate readers",
            ));
        };
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        schema::configure_connection(&conn, true)?;
        Ok(conn)
    }

    pub fn lock_writer(&self) -> Result<MutexGuard<'_, Connection>, AppError> {
        // Any direct writer checkout may mutate DB state; bump generation to prevent stale cache reads.
        self.write_gen.fetch_add(1, Ordering::AcqRel);
        self.writer
            .lock()
            .map_err(|_| AppError::internal("Storage writer mutex poisoned"))
    }

    /// Executes a write closure on the serialized writer connection, retrying transient SQLITE_BUSY up to 3 times.
    pub fn write<F, T>(&self, mut f: F) -> Result<T, AppError>
    where
        F: FnMut(&mut Connection) -> Result<T, AppError>,
    {
        const BACKOFF_MS: [u64; 3] = [25, 75, 200];
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| AppError::internal("Storage writer mutex poisoned"))?;
        let mut out = None;
        for (attempt, delay) in BACKOFF_MS.iter().enumerate() {
            match f(&mut guard) {
                Ok(val) => {
                    out = Some(Ok(val));
                    break;
                }
                Err(err) if err.code == ErrorCode::Busy && attempt < BACKOFF_MS.len() => {
                    thread::sleep(Duration::from_millis(*delay));
                }
                Err(err) => {
                    out = Some(Err(err));
                    break;
                }
            }
        }
        let res = match out {
            Some(r) => r,
            None => f(&mut guard),
        };
        // Always bump write generation after a writer closure (even partial/retried) so caches stay exact.
        self.write_gen.fetch_add(1, Ordering::AcqRel);
        res
    }

    pub fn read<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        if self.db_path.is_some() {
            let conn = {
                let mut pool = self
                    .readers
                    .lock()
                    .map_err(|_| AppError::internal("Storage reader pool mutex poisoned"))?;
                pool.pop()
            };
            let conn = match conn {
                Some(c) => c,
                None => self.open_reader()?,
            };
            let guard = PooledReader {
                pool: &self.readers,
                conn: Some(conn),
            };
            f(guard.conn())
        } else {
            let guard = self
                .writer
                .lock()
                .map_err(|_| AppError::internal("Storage writer mutex poisoned"))?;
            f(&guard)
        }
    }

    /// Returns a fresh, snapshot-consistent in-memory `LexicalIndex` synchronized with both
    /// `Storage::write_gen` and SQLite `PRAGMA data_version`.
    pub fn lexical_index(&self, conn: &Connection) -> Result<Option<Arc<LexicalIndex>>, AppError> {
        let gen = self.write_gen.load(Ordering::Acquire);
        let data_ver: i64 = conn.query_row("PRAGMA data_version;", [], |r| r.get(0))?;

        if let Ok(guard) = self.lexical_cache.read() {
            if let Some(ref idx) = *guard {
                if idx.write_gen == gen && idx.data_version == data_ver {
                    return Ok(Some(Arc::clone(idx)));
                }
            }
        }

        let built = LexicalIndex::build(conn, gen, data_ver)?.map(Arc::new);
        if let Ok(mut guard) = self.lexical_cache.write() {
            // Only store if no newer write raced ahead while building.
            if self.write_gen.load(Ordering::Acquire) == gen {
                *guard = built.clone();
            }
        }
        Ok(built)
    }

    pub fn get_settings(&self) -> Result<Settings, AppError> {
        self.read(settings::get_settings)
    }

    pub fn update_settings(&self, next: &Settings) -> Result<(), AppError> {
        self.write(|conn| settings::update_settings(conn, next))
    }
}
