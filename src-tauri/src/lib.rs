pub mod commands;
pub mod desktop;
pub mod dto;
pub mod error;
pub mod library;
pub mod parser;
pub mod search;
pub mod semantic;
pub mod storage;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{Emitter, Manager};

use crate::dto::{
    AppNotificationEvent, FilesChangedEvent, IndexingProgressEvent, ModelDownloadProgressEvent,
    SemanticProgressEvent,
};
use crate::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use crate::search::retriever::SearchCancellation;
use crate::semantic::download::DownloadProgressSink;
use crate::semantic::manager::{ManagerEventSink, SemanticManager};
use crate::semantic::worker::SemanticEventSink;
use crate::storage::Storage;

pub struct AppState {
    pub storage: Storage,
    pub watcher: Arc<LibraryWatcher>,
    pub event_sink: Arc<dyn EventSink>,
    pub search_cancel: SearchCancellation,
    pub semantic: Arc<SemanticManager>,
}

struct TauriEventSink {
    app: tauri::AppHandle,
    semantic_wake: std::sync::OnceLock<Arc<SemanticManager>>,
}

impl TauriEventSink {
    fn new(app: tauri::AppHandle) -> Self {
        Self {
            app,
            semantic_wake: std::sync::OnceLock::new(),
        }
    }

    fn bind_semantic(&self, semantic: Arc<SemanticManager>) {
        let _ = self.semantic_wake.set(semantic);
    }
}

impl EventSink for TauriEventSink {
    fn emit_indexing_progress(&self, event: IndexingProgressEvent) {
        let _ = self.app.emit("indexing-progress", event);
    }

    fn emit_files_changed(&self, event: FilesChangedEvent) {
        if let Some(sem) = self.semantic_wake.get() {
            if event.added > 0 || event.modified > 0 {
                sem.notify_library_changed();
            }
        }
        let _ = self.app.emit("files-changed", event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        let _ = self.app.emit("app-notification", event);
    }
}

impl SemanticEventSink for TauriEventSink {
    fn emit_semantic_progress(&self, event: SemanticProgressEvent) {
        let _ = self.app.emit("semantic-progress", event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        let _ = self.app.emit("app-notification", event);
    }
}

impl DownloadProgressSink for TauriEventSink {
    fn on_progress(&self, event: ModelDownloadProgressEvent) {
        let _ = self.app.emit("model-download-progress", event);
    }
}

pub fn app_info_payload() -> dto::AppInfo {
    dto::AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        ipc_version: dto::IPC_VERSION.to_string(),
    }
}

fn app_data_paths(app: &tauri::App) -> Result<(PathBuf, PathBuf), error::AppError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|_| error::AppError::internal("Failed to resolve app data directory"))?;
    std::fs::create_dir_all(&dir)?;
    let models_dir = dir.join("models");
    std::fs::create_dir_all(&models_dir)?;
    Ok((dir.join("xmapseek.db"), models_dir))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let (db_path, models_dir) = app_data_paths(app)?;
            let storage = Storage::open(&db_path)?;
            let tauri_sink = Arc::new(TauriEventSink::new(app.handle().clone()));
            let event_sink: Arc<dyn EventSink> = tauri_sink.clone();
            let manager_sink: Arc<dyn ManagerEventSink> = tauri_sink.clone();

            let semantic = Arc::new(SemanticManager::new(
                storage.clone(),
                models_dir,
                manager_sink,
            )?);
            tauri_sink.bind_semantic(Arc::clone(&semantic));

            let watcher = Arc::new(LibraryWatcher::start(
                storage.clone(),
                WatcherConfig::default(),
                Arc::clone(&event_sink),
            )?);

            let startup_watcher = Arc::clone(&watcher);
            std::thread::spawn(move || {
                let _ = startup_watcher.start_all();
            });

            tracing::info!("storage, semantic manager, and library watcher initialized");
            app.manage(AppState {
                storage,
                watcher,
                event_sink,
                search_cancel: SearchCancellation::new(),
                semantic,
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
            commands::semantic::get_semantic_status,
            commands::semantic::configure_semantic,
            commands::semantic::set_api_key,
            commands::semantic::clear_api_key,
            commands::semantic::download_model,
            commands::semantic::cancel_model_download,
            commands::semantic::test_semantic_connection,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
