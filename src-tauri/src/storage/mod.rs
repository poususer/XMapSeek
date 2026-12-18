pub mod directories;
pub mod embeddings;
pub mod exclusions;
pub mod files;
pub mod fts;
pub mod lex;
pub mod model_registry;
pub mod queries;
pub mod schema;
pub mod settings;
pub mod topics;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::dto::Settings;
use crate::error::{AppError, ErrorCode};

#[derive(Clone)]
pub struct Storage {
    writer: Arc<Mutex<Connection>>,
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
        let mut guard = self.lock_writer()?;
        for (attempt, delay) in BACKOFF_MS.iter().enumerate() {
            match f(&mut guard) {
                Ok(val) => return Ok(val),
                Err(err) if err.code == ErrorCode::Busy && attempt < BACKOFF_MS.len() => {
                    thread::sleep(Duration::from_millis(*delay));
                }
                Err(err) => return Err(err),
            }
        }
        f(&mut guard)
    }

    pub fn read<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&Connection) -> Result<T, AppError>,
    {
        if self.db_path.is_some() {
            let conn = self.open_reader()?;
            f(&conn)
        } else {
            let guard = self.lock_writer()?;
            f(&guard)
        }
    }

    pub fn get_settings(&self) -> Result<Settings, AppError> {
        self.read(settings::get_settings)
    }

    pub fn update_settings(&self, next: &Settings) -> Result<(), AppError> {
        self.write(|conn| settings::update_settings(conn, next))
    }
}
