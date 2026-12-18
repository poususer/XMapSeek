use std::sync::Arc;

use tauri::State;

use crate::dto::{
    ModelDownloadSource, ModelTier, SemanticConfig, SemanticConnectionTestResult, SemanticStatus,
};
use crate::error::AppError;
use crate::semantic::manager::SemanticManager;
use crate::AppState;

pub fn get_semantic_status_impl(semantic: &SemanticManager) -> Result<SemanticStatus, AppError> {
    semantic.get_status()
}

pub fn configure_semantic_impl(
    semantic: &SemanticManager,
    config: SemanticConfig,
) -> Result<SemanticStatus, AppError> {
    let status = semantic.configure(config)?;
    semantic.storage().refresh_config_backup()?;
    Ok(status)
}

pub fn set_api_key_impl(semantic: &SemanticManager, secret: String) -> Result<(), AppError> {
    semantic.set_api_key(&secret)
}

pub fn clear_api_key_impl(semantic: &SemanticManager) -> Result<(), AppError> {
    semantic.clear_api_key()
}

pub fn download_model_impl(
    semantic: &SemanticManager,
    tier: ModelTier,
    source: ModelDownloadSource,
) -> Result<(), AppError> {
    semantic.download_model(tier, source)?;
    Ok(())
}

pub fn cancel_model_download_impl(semantic: &SemanticManager) -> Result<(), AppError> {
    semantic.cancel_model_download()
}

pub fn test_semantic_connection_impl(
    semantic: &SemanticManager,
) -> Result<SemanticConnectionTestResult, AppError> {
    semantic.test_connection()
}

#[tauri::command]
pub fn get_semantic_status(state: State<'_, AppState>) -> Result<SemanticStatus, AppError> {
    get_semantic_status_impl(&state.semantic)
}

#[tauri::command]
pub async fn configure_semantic(
    state: State<'_, AppState>,
    config: SemanticConfig,
) -> Result<SemanticStatus, AppError> {
    let semantic = Arc::clone(&state.semantic);
    let status = tokio::task::spawn_blocking(move || configure_semantic_impl(&semantic, config))
        .await
        .map_err(|_| AppError::internal("Semantic configuration task panicked"))??;
    if state.storage.backup_path().is_none() {
        state.refresh_config_backup()?;
    }
    Ok(status)
}

#[tauri::command]
pub fn set_api_key(state: State<'_, AppState>, secret: String) -> Result<(), AppError> {
    set_api_key_impl(&state.semantic, secret)
}

#[tauri::command]
pub fn clear_api_key(state: State<'_, AppState>) -> Result<(), AppError> {
    clear_api_key_impl(&state.semantic)
}

#[tauri::command]
pub async fn download_model(
    state: State<'_, AppState>,
    tier: ModelTier,
    source: ModelDownloadSource,
) -> Result<(), AppError> {
    let semantic = Arc::clone(&state.semantic);
    tokio::task::spawn_blocking(move || download_model_impl(&semantic, tier, source))
        .await
        .map_err(|_| AppError::internal("Model download task panicked"))?
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>) -> Result<(), AppError> {
    cancel_model_download_impl(&state.semantic)
}

#[tauri::command]
pub async fn test_semantic_connection(
    state: State<'_, AppState>,
) -> Result<SemanticConnectionTestResult, AppError> {
    let semantic = Arc::clone(&state.semantic);
    tokio::task::spawn_blocking(move || test_semantic_connection_impl(&semantic))
        .await
        .map_err(|_| AppError::internal("Semantic connection test panicked"))?
}
