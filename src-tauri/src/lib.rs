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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::ShortcutState;

use crate::desktop::lifecycle::TauriGlobalHotkeyBackend;
use crate::desktop::locate::LocateCoordinator;
use crate::dto::{
    AppNotificationEvent, FilesChangedEvent, IndexingProgressEvent, ModelDownloadProgressEvent,
    SemanticProgressEvent,
};
use crate::error::AppError;
use crate::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use crate::search::retriever::SearchCancellation;
use crate::semantic::download::DownloadProgressSink;
use crate::semantic::manager::{ManagerEventSink, SemanticManager};
use crate::semantic::worker::SemanticEventSink;
use crate::storage::settings::get_scanning_paused_reason;
use crate::storage::Storage;

pub use crate::desktop::lifecycle::{
    graceful_shutdown_with_deadline, normalize_shortcut, DesktopLifecycle, GlobalHotkeyBackend,
    HotkeyCoordinator, MemoryHotkeyBackend, ShutdownReport, WindowAction,
    DEFAULT_SHUTDOWN_DEADLINE,
};
pub use crate::desktop::redaction::{
    init_redacted_tracing, redact_log_message, RedactingWriter, SharedBufferHandle, SharedLogBuffer,
};
pub use crate::storage::recovery::{
    backup_stale_marker_path, backup_user_config, open_storage_with_recovery, BackupDirectory,
    BackupExclusion, RecoveryOpenResult, StartupNoticeBuffer, UserConfigBackup,
};
pub(crate) use crate::storage::recovery::{
    backup_user_config_locked, write_backup_stale_marker_synced,
};

pub struct AppState {
    pub storage: Storage,
    pub watcher: Arc<LibraryWatcher>,
    pub event_sink: Arc<dyn EventSink>,
    pub search_cancel: SearchCancellation,
    pub semantic: Arc<SemanticManager>,
    pub locate_coordinator: Arc<LocateCoordinator>,
    pub hotkey: Arc<HotkeyCoordinator>,
    pub lifecycle: Arc<Mutex<DesktopLifecycle>>,
    pub db_path: PathBuf,
    pub backup_path: PathBuf,
    pub shutdown_done: Arc<AtomicBool>,
    pub startup_notices: Arc<StartupNoticeBuffer>,
}

impl AppState {
    pub fn indexing_status(&self) -> Result<dto::IndexingStatus, AppError> {
        let mut status = self.watcher.indexing_status()?;
        let notices = self
            .startup_notices
            .snapshot(status.paused_reason.as_deref());
        if !notices.is_empty() {
            status.startup_notices = Some(notices);
        }
        Ok(status)
    }

    pub fn refresh_config_backup(&self) -> Result<(), AppError> {
        backup_user_config(&self.storage, &self.backup_path)
    }

    pub fn ensure_backup_synced(&self) -> Result<(), AppError> {
        if self.storage.backup_path().is_none() {
            self.refresh_config_backup()?;
        }
        Ok(())
    }

    pub fn shutdown_once(&self, deadline: Duration) -> ShutdownReport {
        if self
            .shutdown_done
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return ShutdownReport {
                completed_within_deadline: true,
                elapsed: Duration::ZERO,
            };
        }
        if let Ok(mut lc) = self.lifecycle.lock() {
            lc.begin_quit();
        }
        let paused = self
            .storage
            .read(get_scanning_paused_reason)
            .ok()
            .flatten()
            .is_some();
        if !paused {
            if let Err(err) = self.refresh_config_backup() {
                tracing::warn!(
                    stage = "shutdown",
                    error = %err.message,
                    "failed to refresh config backup during shutdown"
                );
            }
        }
        graceful_shutdown_with_deadline(
            &self.watcher,
            &self.semantic,
            &self.search_cancel,
            &self.storage,
            deadline,
        )
    }
}

struct TauriEventSink {
    app: tauri::AppHandle,
    semantic_wake: OnceLock<Arc<SemanticManager>>,
    startup_notices: Arc<StartupNoticeBuffer>,
}

impl TauriEventSink {
    fn new(app: tauri::AppHandle, startup_notices: Arc<StartupNoticeBuffer>) -> Self {
        Self {
            app,
            semantic_wake: OnceLock::new(),
            startup_notices,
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
        self.startup_notices.record(&event);
        let _ = self.app.emit("app-notification", event);
    }
}

impl SemanticEventSink for TauriEventSink {
    fn emit_semantic_progress(&self, event: SemanticProgressEvent) {
        let _ = self.app.emit("semantic-progress", event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.startup_notices.record(&event);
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

fn app_data_paths(app: &tauri::App) -> Result<(PathBuf, PathBuf, PathBuf), error::AppError> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|_| error::AppError::internal("Failed to resolve app data directory"))?;
    std::fs::create_dir_all(&dir)?;
    let models_dir = dir.join("models");
    std::fs::create_dir_all(&models_dir)?;
    Ok((
        dir.join("xmapseek.db"),
        models_dir,
        dir.join("xmapseek.config-backup.json"),
    ))
}

fn apply_window_action(app: &tauri::AppHandle, action: WindowAction) {
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    match action {
        WindowAction::ShowAndFocus => {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
        WindowAction::Hide | WindowAction::HidePreventClose => {
            let _ = win.hide();
        }
        WindowAction::AllowClose | WindowAction::Noop => {}
    }
}

fn dispatch_lifecycle(
    app: &tauri::AppHandle,
    fallback: WindowAction,
    f: impl FnOnce(&mut DesktopLifecycle) -> WindowAction,
) {
    let action = app
        .try_state::<AppState>()
        .and_then(|s| s.lifecycle.lock().ok().map(|mut l| f(&mut l)))
        .unwrap_or(fallback);
    apply_window_action(app, action);
}

fn build_tray_icon(app: &tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let show_item = MenuItemBuilder::with_id("show", "显示窗口").build(app)?;
    let hide_item = MenuItemBuilder::with_id("hide", "隐藏窗口").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "退出 XMapSeek").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&show_item, &hide_item, &quit_item])
        .build()?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("XMapSeek")
        .show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                dispatch_lifecycle(app, WindowAction::ShowAndFocus, |l| l.on_show_requested())
            }
            "hide" => dispatch_lifecycle(app, WindowAction::Hide, |l| l.on_hide_requested()),
            "quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = state.shutdown_once(DEFAULT_SHUTDOWN_DEADLINE);
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                dispatch_lifecycle(tray.app_handle(), WindowAction::ShowAndFocus, |l| {
                    l.on_tray_toggle()
                });
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_redacted_tracing();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            dispatch_lifecycle(app, WindowAction::ShowAndFocus, |l| l.on_second_instance());
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        dispatch_lifecycle(app, WindowAction::ShowAndFocus, |l| {
                            l.on_hotkey_triggered()
                        });
                    }
                })
                .build(),
        )
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let app = window.app_handle();
                let action = app
                    .try_state::<AppState>()
                    .and_then(|s| s.lifecycle.lock().ok().map(|mut l| l.on_close_requested()))
                    .unwrap_or(WindowAction::HidePreventClose);
                if action == WindowAction::HidePreventClose {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            tauri::WindowEvent::Focused(focused) => {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    if let Ok(mut lc) = state.lifecycle.lock() {
                        lc.set_focused(*focused);
                    }
                }
            }
            _ => {}
        })
        .setup(|app| {
            let (db_path, models_dir, backup_path) = app_data_paths(app)?;
            let startup_notices = Arc::new(StartupNoticeBuffer::new());
            let tauri_sink = Arc::new(TauriEventSink::new(
                app.handle().clone(),
                Arc::clone(&startup_notices),
            ));
            let event_sink: Arc<dyn EventSink> = tauri_sink.clone();
            let manager_sink: Arc<dyn ManagerEventSink> = tauri_sink.clone();

            let recovery =
                open_storage_with_recovery(&db_path, &backup_path, Some(event_sink.as_ref()))?;
            let storage = recovery.storage;
            if !recovery.scanning_paused_for_confirmation {
                if let Err(err) = storage.refresh_config_backup() {
                    tracing::warn!(
                        stage = "startup",
                        error = %err.message,
                        "failed to refresh initial config backup"
                    );
                }
            }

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

            if !recovery.scanning_paused_for_confirmation {
                let startup_watcher = Arc::clone(&watcher);
                let notices_bg = Arc::clone(&startup_notices);
                std::thread::spawn(move || {
                    startup_watcher.start_all_with_reporting();
                    notices_bg.mark_startup_scan_finished();
                });
            } else {
                startup_notices.mark_startup_scan_finished();
            }

            let tray_ok = build_tray_icon(app).is_ok();
            let lifecycle = Arc::new(Mutex::new(DesktopLifecycle::new(true, tray_ok)));

            let hotkey_backend: Arc<dyn GlobalHotkeyBackend> = Arc::new(TauriGlobalHotkeyBackend {
                app: app.handle().clone(),
            });
            let hotkey = Arc::new(HotkeyCoordinator::new(hotkey_backend));
            let settings = storage.get_settings().unwrap_or_default();
            let _ = hotkey.init_startup(&settings.shortcut, Some(event_sink.as_ref()));

            tracing::info!(
                stage = "startup",
                tray_ok = tray_ok,
                recovered_db = recovery.recovered_from_corruption,
                scanning_paused = recovery.scanning_paused_for_confirmation,
                "storage, semantic manager, watcher, tray, and hotkey initialized"
            );

            app.manage(AppState {
                storage,
                watcher,
                event_sink,
                search_cancel: SearchCancellation::new(),
                semantic,
                locate_coordinator: Arc::new(LocateCoordinator::new()),
                hotkey,
                lifecycle,
                db_path,
                backup_path,
                shutdown_done: Arc::new(AtomicBool::new(false)),
                startup_notices,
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
            commands::tree::copy_branch_markdown,
            commands::tree::open_file_and_locate,
            commands::tree::reveal_in_file_manager,
            commands::semantic::get_semantic_status,
            commands::semantic::configure_semantic,
            commands::semantic::set_api_key,
            commands::semantic::clear_api_key,
            commands::semantic::download_model,
            commands::semantic::cancel_model_download,
            commands::semantic::test_semantic_connection,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = state.shutdown_once(DEFAULT_SHUTDOWN_DEADLINE);
                }
            }
        });
}
