use std::collections::HashSet;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::dto::{AppNotificationEvent, NotificationLevel, Settings};
use crate::error::{AppError, ErrorCode};
use crate::library::watcher::{EventSink, LibraryWatcher};
use crate::search::retriever::SearchCancellation;
use crate::semantic::manager::SemanticManager;
use crate::storage::Storage;

pub const DEFAULT_SHUTDOWN_DEADLINE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    ShowAndFocus,
    Hide,
    HidePreventClose,
    AllowClose,
    Noop,
}

/// Pure state machine managing window visibility, focus, Esc hide, and quit lifecycle (`W4-B01`).
/// Structural invariant enforced by all transitions:
/// - `quitting == true` is terminal (`visible == false` is preserved on close, all toggles are `Noop`).
/// - `!visible` implies `!focused` (`set_focused(true)` is ignored while hidden or quitting).
#[derive(Debug, Clone)]
pub struct DesktopLifecycle {
    pub visible: bool,
    pub focused: bool,
    pub quitting: bool,
    pub tray_available: bool,
}

impl Default for DesktopLifecycle {
    fn default() -> Self {
        Self {
            visible: true,
            focused: true,
            quitting: false,
            tray_available: true,
        }
    }
}

impl DesktopLifecycle {
    pub fn new(visible: bool, tray_available: bool) -> Self {
        Self {
            visible,
            focused: visible,
            quitting: false,
            tray_available,
        }
    }

    /// Asserts internal state invariants (used in unit/property tests).
    pub fn invariants_hold(&self) -> bool {
        !(!self.visible && self.focused) && !(self.quitting && self.focused)
    }

    pub fn on_hotkey_triggered(&mut self) -> WindowAction {
        if self.quitting {
            return WindowAction::Noop;
        }
        if self.visible && self.focused {
            self.visible = false;
            self.focused = false;
            WindowAction::Hide
        } else {
            self.visible = true;
            self.focused = true;
            WindowAction::ShowAndFocus
        }
    }

    pub fn on_tray_toggle(&mut self) -> WindowAction {
        if self.quitting {
            return WindowAction::Noop;
        }
        if self.visible {
            self.visible = false;
            self.focused = false;
            WindowAction::Hide
        } else {
            self.visible = true;
            self.focused = true;
            WindowAction::ShowAndFocus
        }
    }

    pub fn on_show_requested(&mut self) -> WindowAction {
        if self.quitting {
            return WindowAction::Noop;
        }
        self.visible = true;
        self.focused = true;
        WindowAction::ShowAndFocus
    }

    pub fn on_hide_requested(&mut self) -> WindowAction {
        if self.quitting {
            return WindowAction::Noop;
        }
        if self.visible {
            self.visible = false;
            self.focused = false;
            WindowAction::Hide
        } else {
            WindowAction::Noop
        }
    }

    pub fn on_escape_pressed(&mut self) -> WindowAction {
        self.on_hide_requested()
    }

    pub fn on_second_instance(&mut self) -> WindowAction {
        self.on_show_requested()
    }

    pub fn on_close_requested(&mut self) -> WindowAction {
        if self.quitting {
            WindowAction::AllowClose
        } else {
            self.visible = false;
            self.focused = false;
            WindowAction::HidePreventClose
        }
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused && self.visible && !self.quitting;
    }

    pub fn begin_quit(&mut self) {
        self.quitting = true;
        self.focused = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownReport {
    pub completed_within_deadline: bool,
    pub elapsed: Duration,
}

/// Stops search, semantic worker, watcher, clears idle readers, and checkpoints SQLite WAL within `deadline`.
pub fn graceful_shutdown_with_deadline(
    watcher: &Arc<LibraryWatcher>,
    semantic: &Arc<SemanticManager>,
    search_cancel: &SearchCancellation,
    storage: &Storage,
    deadline: Duration,
) -> ShutdownReport {
    let started = Instant::now();
    let _ = search_cancel.next_token();

    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let watcher_bg = Arc::clone(watcher);
    let semantic_bg = Arc::clone(semantic);
    let storage_bg = storage.clone();

    std::thread::spawn(move || {
        semantic_bg.shutdown();
        watcher_bg.shutdown();
        storage_bg.clear_reader_pool();
        let _ = storage_bg.write(|conn| {
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
            Ok(())
        });
        let _ = tx.send(());
    });

    let completed = rx.recv_timeout(deadline).is_ok();
    let elapsed = started.elapsed();
    tracing::info!(
        stage = "shutdown",
        completed = completed,
        elapsed_ms = elapsed.as_millis() as u64,
        "graceful shutdown finished"
    );
    ShutdownReport {
        completed_within_deadline: completed,
        elapsed,
    }
}

/// Validates and normalizes a shortcut string into canonical form (`W4-B02`).
pub fn normalize_shortcut(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::with_field(
            ErrorCode::InvalidArgument,
            "shortcut",
            "Shortcut must not be empty",
        ));
    }
    Shortcut::from_str(trimmed).map_err(|_| {
        AppError::with_field(
            ErrorCode::InvalidArgument,
            "shortcut",
            "Invalid shortcut syntax",
        )
    })?;

    let parts: Vec<String> = trimmed
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match s.to_ascii_lowercase().as_str() {
            "alt" => "Alt".to_string(),
            "ctrl" | "control" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "super" | "meta" | "win" | "cmd" | "command" => "Super".to_string(),
            "commandorcontrol" | "cmdorctrl" => "CommandOrControl".to_string(),
            "space" => "Space".to_string(),
            _ if s.len() == 1 => s.to_ascii_uppercase(),
            _ => {
                let mut chars = s.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            }
        })
        .collect();
    Ok(parts.join("+"))
}

pub trait GlobalHotkeyBackend: Send + Sync {
    fn register(&self, shortcut: &str) -> Result<(), AppError>;
    fn unregister(&self, shortcut: &str) -> Result<(), AppError>;
}

pub(crate) struct TauriGlobalHotkeyBackend {
    pub(crate) app: tauri::AppHandle,
}

impl GlobalHotkeyBackend for TauriGlobalHotkeyBackend {
    fn register(&self, shortcut: &str) -> Result<(), AppError> {
        let parsed = Shortcut::from_str(shortcut).map_err(|_| {
            AppError::with_field(
                ErrorCode::InvalidArgument,
                "shortcut",
                "Invalid shortcut syntax",
            )
        })?;
        self.app.global_shortcut().register(parsed).map_err(|_| {
            AppError::with_field(
                ErrorCode::HotkeyConflict,
                "shortcut",
                "Global shortcut is already in use by another application",
            )
        })
    }

    fn unregister(&self, shortcut: &str) -> Result<(), AppError> {
        if let Ok(parsed) = Shortcut::from_str(shortcut) {
            let _ = self.app.global_shortcut().unregister(parsed);
        }
        Ok(())
    }
}

/// Deterministic in-memory hotkey backend for tests (`W4-B02`).
#[derive(Debug, Default)]
pub struct MemoryHotkeyBackend {
    registered: Mutex<HashSet<String>>,
    conflicts: Mutex<HashSet<String>>,
}

impl MemoryHotkeyBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_conflict(&self, shortcut: &str, conflicts: bool) {
        let key = normalize_shortcut(shortcut).unwrap_or_else(|_| shortcut.to_string());
        if let Ok(mut guard) = self.conflicts.lock() {
            if conflicts {
                guard.insert(key);
            } else {
                guard.remove(&key);
            }
        }
    }

    pub fn registered_shortcuts(&self) -> Vec<String> {
        self.registered
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }
}

impl GlobalHotkeyBackend for MemoryHotkeyBackend {
    fn register(&self, shortcut: &str) -> Result<(), AppError> {
        let key = normalize_shortcut(shortcut)?;
        let is_conflict = self
            .conflicts
            .lock()
            .map(|g| g.contains(&key))
            .unwrap_or(false);
        if is_conflict {
            return Err(AppError::with_field(
                ErrorCode::HotkeyConflict,
                "shortcut",
                "Global shortcut conflict",
            ));
        }
        let mut reg = self
            .registered
            .lock()
            .map_err(|_| AppError::internal("MemoryHotkeyBackend lock poisoned"))?;
        reg.insert(key);
        Ok(())
    }

    fn unregister(&self, shortcut: &str) -> Result<(), AppError> {
        let key = normalize_shortcut(shortcut).unwrap_or_else(|_| shortcut.to_string());
        if let Ok(mut reg) = self.registered.lock() {
            reg.remove(&key);
        }
        Ok(())
    }
}

pub struct HotkeyCoordinator {
    backend: Arc<dyn GlobalHotkeyBackend>,
    update_lock: Mutex<()>,
    active_shortcut: Mutex<Option<String>>,
}

impl HotkeyCoordinator {
    pub fn new(backend: Arc<dyn GlobalHotkeyBackend>) -> Self {
        Self {
            backend,
            update_lock: Mutex::new(()),
            active_shortcut: Mutex::new(None),
        }
    }

    pub fn active_shortcut(&self) -> Option<String> {
        self.active_shortcut.lock().ok().and_then(|g| g.clone())
    }

    pub fn init_startup(
        &self,
        shortcut: &str,
        sink: Option<&dyn EventSink>,
    ) -> Result<(), AppError> {
        let normalized = normalize_shortcut(shortcut)?;
        match self.backend.register(&normalized) {
            Ok(()) => {
                if let Ok(mut active) = self.active_shortcut.lock() {
                    *active = Some(normalized);
                }
                Ok(())
            }
            Err(err) => {
                tracing::warn!(
                    stage = "hotkey_startup",
                    code = err.code.as_str(),
                    "failed to register global shortcut; tray remains active"
                );
                if let Some(s) = sink {
                    s.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code: err.code.as_str().to_string(),
                        message: "Global shortcut conflict; use system tray to open XMapSeek"
                            .to_string(),
                    });
                }
                Err(err)
            }
        }
    }

    /// Atomically and idempotently updates settings and global hotkey registration (`W4-B02`).
    pub fn update_settings(
        &self,
        storage: &Storage,
        next: &Settings,
    ) -> Result<Settings, AppError> {
        let normalized_next = Settings {
            shortcut: normalize_shortcut(&next.shortcut)?,
            locate_enabled: next.locate_enabled,
        };

        let _serial = self
            .update_lock
            .lock()
            .map_err(|_| AppError::internal("Hotkey coordinator lock poisoned"))?;

        let current = storage.get_settings()?;
        let normalized_current_shortcut = normalize_shortcut(&current.shortcut)
            .unwrap_or_else(|_| current.shortcut.trim().to_string());

        let currently_registered = self
            .active_shortcut
            .lock()
            .map_err(|_| AppError::internal("Hotkey state lock poisoned"))?
            .clone();

        if current.locate_enabled == normalized_next.locate_enabled
            && normalized_current_shortcut == normalized_next.shortcut
            && currently_registered.as_deref() == Some(normalized_next.shortcut.as_str())
        {
            return Ok(normalized_next);
        }

        let shortcut_changed = normalized_current_shortcut != normalized_next.shortcut
            || currently_registered.as_deref() != Some(normalized_next.shortcut.as_str());

        if shortcut_changed {
            // Register new shortcut before unregistering old one so conflicts preserve the old hotkey.
            self.backend.register(&normalized_next.shortcut)?;
            if let Some(ref old) = currently_registered {
                if old != &normalized_next.shortcut {
                    let _ = self.backend.unregister(old);
                }
            }
        }

        if let Err(db_err) = storage.update_settings(&normalized_next) {
            if shortcut_changed {
                let _ = self.backend.unregister(&normalized_next.shortcut);
                if let Some(ref old) = currently_registered {
                    let _ = self.backend.register(old);
                }
            }
            return Err(db_err);
        }

        if let Ok(mut active) = self.active_shortcut.lock() {
            *active = Some(normalized_next.shortcut.clone());
        }

        Ok(normalized_next)
    }
}
