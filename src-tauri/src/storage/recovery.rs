use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::dto::{
    AppNotificationEvent, ExclusionKind, Id, NotificationLevel, SemanticConfig, Settings,
};
use crate::error::{AppError, ErrorCode};
use crate::library::exclusion::{add_directory_checked, add_exclusion};
use crate::library::watcher::EventSink;
use crate::storage::directories::list_directories;
use crate::storage::exclusions::list_exclusions;
use crate::storage::settings::{
    get_config_backup_stale, get_scanning_paused_reason, get_semantic_config,
    set_config_backup_stale, set_scanning_paused_reason, set_semantic_config,
};
use crate::storage::Storage;

#[derive(Debug, Default)]
pub struct StartupNoticeBuffer {
    notices: Mutex<Vec<AppNotificationEvent>>,
    startup_scan_finished: AtomicBool,
    frontend_polled: AtomicBool,
}

impl StartupNoticeBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&self, event: &AppNotificationEvent) {
        if self.startup_scan_finished.load(Ordering::SeqCst)
            && self.frontend_polled.load(Ordering::SeqCst)
        {
            return;
        }
        if let Ok(mut buf) = self.notices.lock() {
            let duplicate = buf
                .iter()
                .any(|existing| existing.code == event.code && existing.level == event.level);
            if !duplicate && buf.len() < 16 {
                buf.push(event.clone());
            }
        }
    }

    pub fn mark_startup_scan_finished(&self) {
        self.startup_scan_finished.store(true, Ordering::SeqCst);
    }

    pub fn snapshot(&self, paused_reason: Option<&str>) -> Vec<AppNotificationEvent> {
        self.frontend_polled.store(true, Ordering::SeqCst);
        self.notices
            .lock()
            .map(|g| {
                g.iter()
                    .filter(|n| !(paused_reason.is_none() && n.code == "SCANNING_PAUSED"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupDirectory {
    pub path: String,
    pub alias: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupExclusion {
    pub dir_path: String,
    pub kind: ExclusionKind,
    pub rel_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserConfigBackup {
    pub version: u32,
    pub settings: Settings,
    pub directories: Vec<BackupDirectory>,
    pub exclusions: Vec<BackupExclusion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_config: Option<SemanticConfig>,
}

pub fn backup_stale_marker_path(backup_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.stale", backup_path.display()))
}

pub(crate) fn write_backup_stale_marker_synced(backup_path: &Path) -> Result<(), AppError> {
    let stale_path = backup_stale_marker_path(backup_path);
    if let Some(parent) = stale_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut file = std::fs::File::create(&stale_path)?;
    file.write_all(b"stale\n")?;
    file.sync_all()?;
    Ok(())
}

fn mark_config_backup_stale(storage: &Storage, backup_path: &Path) {
    if write_backup_stale_marker_synced(backup_path).is_err() && backup_path.is_file() {
        let _ = std::fs::remove_file(backup_path);
    }
    let _ = storage.write(|conn| set_config_backup_stale(conn, true));
}

/// Persists non-secret user configuration (directories, exclusions, settings, semantic config) for corruption recovery.
pub fn backup_user_config(storage: &Storage, backup_path: &Path) -> Result<(), AppError> {
    let _guard = storage.lock_backup()?;
    backup_user_config_locked(storage, backup_path)
}

pub(crate) fn backup_user_config_locked(
    storage: &Storage,
    backup_path: &Path,
) -> Result<(), AppError> {
    let tmp = PathBuf::from(format!("{}.part", backup_path.display()));
    let stale_path = backup_stale_marker_path(backup_path);

    let res: Result<(), AppError> = (|| {
        let (settings, semantic_config, dirs, exclusions) = storage.read(|conn| {
            let settings = crate::storage::settings::get_settings(conn)?;
            let semantic_config = get_semantic_config(conn)?;
            let dirs = list_directories(conn)?;
            let exs = list_exclusions(conn, None)?;
            Ok((settings, semantic_config, dirs, exs))
        })?;

        let dir_map: HashMap<Id, String> = dirs.iter().map(|d| (d.id, d.path.clone())).collect();
        let backup = UserConfigBackup {
            version: 1,
            settings,
            directories: dirs
                .into_iter()
                .map(|d| BackupDirectory {
                    path: d.path,
                    alias: d.alias,
                    enabled: d.enabled,
                })
                .collect(),
            exclusions: exclusions
                .into_iter()
                .filter_map(|e| {
                    dir_map.get(&e.dir_id).map(|dir_path| BackupExclusion {
                        dir_path: dir_path.clone(),
                        kind: e.kind,
                        rel_path: e.rel_path,
                    })
                })
                .collect(),
            semantic_config,
        };

        if let Some(parent) = backup_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(&backup)?;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        if storage.should_fail_backup_write_for_test() {
            return Err(AppError::from(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Simulated config backup write failure",
            )));
        }
        std::fs::rename(&tmp, backup_path)?;
        if stale_path.exists() {
            std::fs::remove_file(&stale_path)?;
        }
        Ok(())
    })();

    match res {
        Ok(()) => {
            let _ = storage.write(|conn| set_config_backup_stale(conn, false));
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            mark_config_backup_stale(storage, backup_path);
            Err(err)
        }
    }
}

pub struct RecoveryOpenResult {
    pub storage: Storage,
    pub recovered_from_corruption: bool,
    pub quarantine_path: Option<PathBuf>,
    pub scanning_paused_for_confirmation: bool,
}

fn check_db_integrity(storage: &Storage) -> Result<(), AppError> {
    let verdict: String = storage.read(|conn| {
        conn.query_row("PRAGMA integrity_check(1);", [], |r| r.get(0))
            .map_err(AppError::from)
    })?;
    if verdict.eq_ignore_ascii_case("ok") {
        Ok(())
    } else {
        Err(AppError::new(
            ErrorCode::Internal,
            "SQLite integrity check failed",
        ))
    }
}

fn quarantine_corrupt_db(db_path: &Path) -> Result<PathBuf, AppError> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let file_name = db_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("xmapseek.db");
    let quarantine = db_path.with_file_name(format!("{file_name}.corrupt-{ts}"));
    if db_path.exists() {
        std::fs::rename(db_path, &quarantine)?;
    }
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", db_path.display(), suffix));
        if sidecar.exists() {
            let _ = std::fs::remove_file(sidecar);
        }
    }
    Ok(quarantine)
}

fn has_valid_sqlite_header(db_path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(db_path) else {
        return true;
    };
    if meta.len() == 0 {
        return true;
    }
    if meta.len() < 100 {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(db_path) else {
        return false;
    };
    let mut magic = [0u8; 16];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    &magic == b"SQLite format 3\0"
}

/// Opens SQLite storage, quarantining and rebuilding from config backup if integrity fails (`G10`).
pub fn open_storage_with_recovery(
    db_path: &Path,
    backup_path: &Path,
    sink: Option<&dyn EventSink>,
) -> Result<RecoveryOpenResult, AppError> {
    if !db_path.exists() || has_valid_sqlite_header(db_path) {
        match Storage::open(db_path) {
            Ok(mut storage) => match check_db_integrity(&storage) {
                Ok(()) => {
                    storage.set_backup_path(backup_path);
                    let persisted_paused = storage
                        .read(get_scanning_paused_reason)
                        .ok()
                        .flatten()
                        .is_some();
                    let backup_stale = storage.read(get_config_backup_stale).ok().unwrap_or(false)
                        || backup_stale_marker_path(backup_path).exists();
                    if !persisted_paused && backup_stale {
                        let _ = backup_user_config(&storage, backup_path);
                    }
                    if persisted_paused {
                        if let Some(s) = sink {
                            s.emit_app_notification(AppNotificationEvent {
                                level: NotificationLevel::Warn,
                                code: "SCANNING_PAUSED".to_string(),
                                message: "Scanning remains paused after database recovery until exclusions are confirmed".to_string(),
                            });
                        }
                    }
                    return Ok(RecoveryOpenResult {
                        storage,
                        recovered_from_corruption: false,
                        quarantine_path: None,
                        scanning_paused_for_confirmation: persisted_paused,
                    });
                }
                Err(_) => {
                    storage.clear_reader_pool();
                    drop(storage);
                }
            },
            Err(err) if err.code == ErrorCode::VersionMismatch => return Err(err),
            Err(_) => {}
        }
    }

    let quarantine = quarantine_corrupt_db(db_path)?;
    let mut storage = Storage::open(db_path)?;
    storage.set_backup_path(backup_path);
    let stale_path = backup_stale_marker_path(backup_path);
    let backup_is_stale = stale_path.exists();
    let mut scanning_paused = backup_is_stale;

    if !backup_path.exists() {
        scanning_paused = true;
    } else {
        match std::fs::read_to_string(backup_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<UserConfigBackup>(&raw).ok())
        {
            Some(backup) => {
                let mut restored_dirs: HashMap<String, Id> = HashMap::new();
                storage.write(|conn| {
                    crate::storage::settings::update_settings(conn, &backup.settings)?;
                    if !backup_is_stale {
                        if let Some(ref sem_cfg) = backup.semantic_config {
                            set_semantic_config(conn, sem_cfg)?;
                        }
                    }
                    for dir in &backup.directories {
                        if Path::new(&dir.path).exists() {
                            match add_directory_checked(conn, &dir.path, dir.alias.as_deref()) {
                                Ok((d, _)) => {
                                    if !dir.enabled
                                        && crate::storage::directories::set_directory_enabled(
                                            conn, d.id, false,
                                        )
                                        .is_err()
                                    {
                                        scanning_paused = true;
                                    }
                                    restored_dirs.insert(dir.path.clone(), d.id);
                                }
                                Err(_) => {
                                    scanning_paused = true;
                                }
                            }
                        } else {
                            scanning_paused = true;
                        }
                    }
                    for ex in &backup.exclusions {
                        if let Some(&dir_id) = restored_dirs.get(&ex.dir_path) {
                            if add_exclusion(conn, dir_id, ex.kind, &ex.rel_path).is_err() {
                                scanning_paused = true;
                            }
                        } else {
                            scanning_paused = true;
                        }
                    }
                    Ok(())
                })?;
            }
            None => {
                scanning_paused = true;
            }
        }
    }

    if scanning_paused {
        storage.write(|conn| {
            set_scanning_paused_reason(conn, Some("dbRecoveryExclusionsUnverified"))
        })?;
    }

    if let Some(s) = sink {
        s.emit_app_notification(AppNotificationEvent {
            level: NotificationLevel::Warn,
            code: if scanning_paused {
                "SCANNING_PAUSED".to_string()
            } else {
                "DB_RECOVERED".to_string()
            },
            message: if scanning_paused {
                "Database rebuilt but exclusions backup could not be verified; scanning paused until confirmed".to_string()
            } else {
                "Corrupt database quarantined and rebuilt from configuration backup".to_string()
            },
        });
    }

    tracing::warn!(
        stage = "db_recovery",
        recovered = true,
        scanning_paused = scanning_paused,
        "quarantined corrupt database and rebuilt clean schema"
    );

    Ok(RecoveryOpenResult {
        storage,
        recovered_from_corruption: true,
        quarantine_path: Some(quarantine),
        scanning_paused_for_confirmation: scanning_paused,
    })
}
