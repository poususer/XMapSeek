pub mod commands;
pub mod dto;
pub mod error;
pub mod library;
pub mod parser;
pub mod search;
pub mod storage;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{Emitter, Manager};

use crate::dto::{AppNotificationEvent, FilesChangedEvent, IndexingProgressEvent};
use crate::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use crate::search::retriever::SearchCancellation;
use crate::storage::Storage;

pub struct AppState {
    pub storage: Storage,
    pub watcher: Arc<LibraryWatcher>,
    pub event_sink: Arc<dyn EventSink>,
    pub search_cancel: SearchCancellation,
}

struct TauriEventSink {
    app: tauri::AppHandle,
}

impl TauriEventSink {
    fn new(app: tauri::AppHandle) -> Self {
        Self { app }
    }
}

impl EventSink for TauriEventSink {
    fn emit_indexing_progress(&self, event: IndexingProgressEvent) {
        let _ = self.app.emit("indexing-progress", event);
    }

    fn emit_files_changed(&self, event: FilesChangedEvent) {
        let _ = self.app.emit("files-changed", event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        let _ = self.app.emit("app-notification", event);
    }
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
            let event_sink: Arc<dyn EventSink> =
                Arc::new(TauriEventSink::new(app.handle().clone()));
            let watcher = Arc::new(LibraryWatcher::start(
                storage.clone(),
                WatcherConfig::default(),
                Arc::clone(&event_sink),
            )?);

            let startup_watcher = Arc::clone(&watcher);
            std::thread::spawn(move || {
                let _ = startup_watcher.start_all();
            });

            tracing::info!("storage and library watcher initialized");
            app.manage(AppState {
                storage,
                watcher,
                event_sink,
                search_cancel: SearchCancellation::new(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::system::get_app_info,
            commands::system::get_settings,
            commands::system::update_settings,
            commands::library::list_directories,
            commands::library::add_directory,
            commands::library::remove_directory,
            commands::library::toggle_directory,
            commands::library::rescan_directory,
            commands::library::list_directory_capsules,
            commands::library::list_exclusions,
            commands::library::add_exclusion,
            commands::library::remove_exclusion,
            commands::library::get_indexing_status,
            commands::search::search,
            commands::tree::get_local_tree,
            commands::tree::get_outline,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
