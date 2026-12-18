use tauri::State;

use crate::dto::{AppInfo, Settings};
use crate::error::{AppError, ErrorCode};
use crate::storage::Storage;
use crate::{app_info_payload, AppState, HotkeyCoordinator};

pub fn get_app_info_impl() -> AppInfo {
    app_info_payload()
}

pub fn get_settings_impl(storage: &Storage) -> Result<Settings, AppError> {
    storage.get_settings()
}

pub fn update_settings_impl(
    storage: &Storage,
    hotkey: &HotkeyCoordinator,
    settings: Settings,
) -> Result<Settings, AppError> {
    validate_settings(&settings)?;
    let updated = hotkey.update_settings(storage, &settings)?;
    storage.refresh_config_backup()?;
    Ok(updated)
}

#[tauri::command]
pub fn get_app_info() -> AppInfo {
    get_app_info_impl()
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, AppError> {
    get_settings_impl(&state.storage)
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, AppError> {
    let updated = update_settings_impl(&state.storage, &state.hotkey, settings)?;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(updated)
}

pub fn validate_settings(settings: &Settings) -> Result<(), AppError> {
    if settings.shortcut.trim().is_empty() {
        return Err(AppError::with_field(
            ErrorCode::InvalidArgument,
            "shortcut",
            "Shortcut must not be empty",
        ));
    }
    Ok(())
}
