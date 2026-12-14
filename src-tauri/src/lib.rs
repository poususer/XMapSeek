pub mod commands;
pub mod dto;
pub mod error;
pub mod parser;
pub mod storage;

use std::path::PathBuf;
use tauri::Manager;

use crate::storage::Storage;

pub struct AppState {
    pub storage: Storage,
}

pub fn app_info_payload() -> dto::AppInfo {
    dto::AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        ipc_version: dto::IPC_VERSION.to_string(),
    }
}

fn default_db_path(app: &tauri::App) -> Result<PathBuf, error::AppError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|_| error::AppError::internal("Failed to resolve app data directory"))?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("xmapseek.db"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let db_path = default_db_path(app)?;
            let storage = Storage::open(&db_path)?;
            tracing::info!("storage initialized");
            app.manage(AppState { storage });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::system::get_app_info,
            commands::system::get_settings,
            commands::system::update_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
