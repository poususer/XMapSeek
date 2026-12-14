use tauri::State;

use crate::dto::{AppInfo, Settings};
use crate::error::{AppError, ErrorCode};
use crate::{app_info_payload, AppState};

#[tauri::command]
pub fn get_app_info() -> AppInfo {
    app_info_payload()
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, AppError> {
    state.storage.get_settings()
}

#[tauri::command]
pub fn update_settings(
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, AppError> {
    validate_settings(&settings)?;
    state.storage.update_settings(&settings)?;
    Ok(settings)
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
