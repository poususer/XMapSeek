use std::sync::Arc;

use tauri::State;

use crate::dto::{
    Capsule, Directory, Exclusion, ExclusionKind, FilesChangedEvent, Id, IndexingStatus,
};
use crate::error::{AppError, ErrorCode};
use crate::library::exclusion;
use crate::library::watcher::{EventSink, LibraryWatcher};
use crate::storage::directories;
use crate::storage::exclusions as dao_exclusions;
use crate::storage::settings::{get_scanning_paused_reason, set_scanning_paused_reason};
use crate::storage::Storage;
use crate::AppState;

fn ensure_scanning_not_paused(storage: &Storage) -> Result<(), AppError> {
    if storage.read(get_scanning_paused_reason)?.is_some() {
        return Err(AppError::new(
            ErrorCode::Busy,
            "Scanning is paused after database recovery; confirm recovery resume first",
        ));
    }
    Ok(())
}

pub fn list_directories_impl(storage: &Storage) -> Result<Vec<Directory>, AppError> {
    storage.read(directories::list_directories)
}

pub fn add_directory_impl(
    storage: &Storage,
    watcher: Option<&Arc<LibraryWatcher>>,
    path: String,
    alias: Option<String>,
) -> Result<Directory, AppError> {
    ensure_scanning_not_paused(storage)?;
    let (dir, newly_created) = storage.mutate_with_backup_guard(|| {
        storage.write(|conn| exclusion::add_directory_checked(conn, &path, alias.as_deref()))
    })?;
    if newly_created {
        if let Some(w) = watcher {
            let w_bg = Arc::clone(w);
            let dir_id = dir.id;
            std::thread::spawn(move || {
                if let Err(err) = w_bg.watch_and_scan_directory(dir_id) {
                    w_bg.report_background_error(dir_id, &err);
                }
            });
        }
    }
    Ok(dir)
}

pub fn remove_directory_impl(
    storage: &Storage,
    watcher: Option<&Arc<LibraryWatcher>>,
    dir_id: Id,
) -> Result<(), AppError> {
    if let Some(w) = watcher {
        w.unwatch_directory(dir_id);
    }
    storage.mutate_with_backup_guard(|| {
        storage.write(|conn| directories::delete_directory(conn, dir_id))?;
        Ok(())
    })
}

pub fn toggle_directory_impl(
    storage: &Storage,
    watcher: Option<&Arc<LibraryWatcher>>,
    dir_id: Id,
    enabled: bool,
) -> Result<(), AppError> {
    if enabled {
        ensure_scanning_not_paused(storage)?;
    }
    let mut db_updated = false;
    let res = storage.mutate_with_backup_guard(|| {
        let found =
            storage.write(|conn| directories::set_directory_enabled(conn, dir_id, enabled))?;
        if !found {
            return Err(AppError::not_found("Directory not found"));
        }
        db_updated = true;
        Ok(())
    });
    if db_updated && !enabled {
        if let Some(w) = watcher {
            w.unwatch_directory(dir_id);
        }
    }
    res?;
    if let Some(w) = watcher {
        if enabled {
            let w_bg = Arc::clone(w);
            std::thread::spawn(move || {
                if let Err(err) = w_bg.watch_and_scan_directory(dir_id) {
                    w_bg.report_background_error(dir_id, &err);
                }
            });
        }
    }
    Ok(())
}

pub fn rescan_directory_impl(
    storage: &Storage,
    watcher: Option<&Arc<LibraryWatcher>>,
    dir_id: Id,
) -> Result<(), AppError> {
    if dir_id == 0 {
        let prev_paused_reason = storage.read(get_scanning_paused_reason)?;
        let res = storage.mutate_with_backup_guard(|| {
            storage.write(|conn| set_scanning_paused_reason(conn, None))
        });
        if let Err(err) = res {
            if let Some(reason) = prev_paused_reason {
                let _ = storage.write(|conn| set_scanning_paused_reason(conn, Some(&reason)));
            }
            return Err(err);
        }
        if let Some(w) = watcher {
            let w_bg = Arc::clone(w);
            std::thread::spawn(move || {
                w_bg.start_all_with_reporting();
            });
        }
        return Ok(());
    }

    ensure_scanning_not_paused(storage)?;
    let exists = storage
        .read(|conn| directories::get_directory(conn, dir_id))?
        .is_some();
    if !exists {
        return Err(AppError::not_found("Directory not found"));
    }
    if let Some(w) = watcher {
        if w.is_watching(dir_id) {
            w.trigger_rescan_async(dir_id)?;
        } else {
            let w_bg = Arc::clone(w);
            std::thread::spawn(move || {
                if let Err(err) = w_bg.watch_and_scan_directory(dir_id) {
                    w_bg.report_background_error(dir_id, &err);
                }
            });
        }
        return Ok(());
    }
    Ok(())
}

pub fn list_directory_capsules_impl(
    storage: &Storage,
    dir_id: Option<Id>,
) -> Result<Vec<Capsule>, AppError> {
    storage.read(|conn| exclusion::list_directory_capsules(conn, dir_id))
}

pub fn list_exclusions_impl(
    storage: &Storage,
    dir_id: Option<Id>,
) -> Result<Vec<Exclusion>, AppError> {
    storage.read(|conn| dao_exclusions::list_exclusions(conn, dir_id))
}

pub fn add_exclusion_impl(
    storage: &Storage,
    sink: Option<&dyn EventSink>,
    dir_id: Id,
    kind: ExclusionKind,
    rel_path: String,
) -> Result<Exclusion, AppError> {
    let mut emitted_change = None;
    let res = storage.mutate_with_backup_guard(|| {
        let change =
            storage.write(|conn| exclusion::add_exclusion(conn, dir_id, kind, &rel_path))?;
        emitted_change = Some(change.clone());
        Ok(change)
    });
    if let Some(ref change) = emitted_change {
        if change.affected_files > 0 {
            if let Some(s) = sink {
                s.emit_files_changed(FilesChangedEvent {
                    dir_id,
                    added: 0,
                    removed: change.affected_files,
                    modified: 0,
                });
            }
        }
    }
    Ok(res?.exclusion)
}

pub fn remove_exclusion_impl(
    storage: &Storage,
    sink: Option<&dyn EventSink>,
    exclusion_id: Id,
) -> Result<(), AppError> {
    let mut emitted_change: Option<exclusion::ExclusionChange> = None;
    let res = storage.mutate_with_backup_guard(|| {
        let removed = storage.write(|conn| exclusion::remove_exclusion(conn, exclusion_id))?;
        emitted_change = removed.clone();
        Ok(removed)
    });
    if let Some(ref change) = emitted_change {
        if change.affected_files > 0 {
            if let Some(s) = sink {
                s.emit_files_changed(FilesChangedEvent {
                    dir_id: change.exclusion.dir_id,
                    added: change.affected_files,
                    removed: 0,
                    modified: 0,
                });
            }
        }
    }
    res?;
    Ok(())
}

#[tauri::command]
pub fn list_directories(state: State<'_, AppState>) -> Result<Vec<Directory>, AppError> {
    list_directories_impl(&state.storage)
}

#[tauri::command]
pub fn add_directory(
    state: State<'_, AppState>,
    path: String,
    alias: Option<String>,
) -> Result<Directory, AppError> {
    let dir = add_directory_impl(&state.storage, Some(&state.watcher), path, alias)?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(dir)
}

#[tauri::command]
pub fn remove_directory(state: State<'_, AppState>, dir_id: Id) -> Result<(), AppError> {
    remove_directory_impl(&state.storage, Some(&state.watcher), dir_id)?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(())
}

#[tauri::command]
pub fn toggle_directory(
    state: State<'_, AppState>,
    dir_id: Id,
    enabled: bool,
) -> Result<(), AppError> {
    toggle_directory_impl(&state.storage, Some(&state.watcher), dir_id, enabled)?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(())
}

#[tauri::command]
pub fn rescan_directory(state: State<'_, AppState>, dir_id: Id) -> Result<(), AppError> {
    rescan_directory_impl(&state.storage, Some(&state.watcher), dir_id)?;
    if dir_id == 0 && state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(())
}

#[tauri::command]
pub fn list_directory_capsules(
    state: State<'_, AppState>,
    dir_id: Option<Id>,
) -> Result<Vec<Capsule>, AppError> {
    list_directory_capsules_impl(&state.storage, dir_id)
}

#[tauri::command]
pub fn list_exclusions(
    state: State<'_, AppState>,
    dir_id: Option<Id>,
) -> Result<Vec<Exclusion>, AppError> {
    list_exclusions_impl(&state.storage, dir_id)
}

#[tauri::command]
pub fn add_exclusion(
    state: State<'_, AppState>,
    dir_id: Id,
    kind: ExclusionKind,
    rel_path: String,
) -> Result<Exclusion, AppError> {
    let ex = add_exclusion_impl(
        &state.storage,
        Some(state.event_sink.as_ref()),
        dir_id,
        kind,
        rel_path,
    )?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(ex)
}

#[tauri::command]
pub fn remove_exclusion(state: State<'_, AppState>, exclusion_id: Id) -> Result<(), AppError> {
    remove_exclusion_impl(
        &state.storage,
        Some(state.event_sink.as_ref()),
        exclusion_id,
    )?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_indexing_status(state: State<'_, AppState>) -> Result<IndexingStatus, AppError> {
    state.indexing_status()
}
