pub mod commands;
pub mod desktop;
pub mod dto;
pub mod error;
pub mod library;
pub mod parser;
pub mod search;
pub mod semantic;
pub mod storage;

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tracing_subscriber::fmt::MakeWriter;

use crate::desktop::locate::LocateCoordinator;
use crate::dto::{
    AppNotificationEvent, ExclusionKind, FilesChangedEvent, Id, IndexingProgressEvent,
    ModelDownloadProgressEvent, NotificationLevel, SemanticConfig, SemanticProgressEvent, Settings,
};
use crate::error::{AppError, ErrorCode};
use crate::library::exclusion::{add_directory_checked, add_exclusion};
use crate::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use crate::search::retriever::SearchCancellation;
use crate::semantic::download::DownloadProgressSink;
use crate::semantic::manager::{ManagerEventSink, SemanticManager};
use crate::semantic::worker::SemanticEventSink;
use crate::storage::directories::list_directories;
use crate::storage::exclusions::list_exclusions;
use crate::storage::settings::{
    get_config_backup_stale, get_scanning_paused_reason, get_semantic_config,
    set_config_backup_stale, set_scanning_paused_reason, set_semantic_config,
};
use crate::storage::Storage;

pub const DEFAULT_SHUTDOWN_DEADLINE: Duration = Duration::from_secs(3);

static TRACING_INIT: OnceLock<()> = OnceLock::new();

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
        // Keep buffering until BOTH initial startup scan finished AND frontend polled status at least once.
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

    /// Reads buffered startup notices non-destructively so repeated status queries before UI subscription never lose them.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    ShowAndFocus,
    Hide,
    HidePreventClose,
    AllowClose,
    Noop,
}

/// Pure state machine managing window visibility, focus, Esc hide, and quit lifecycle (`W4-B01`).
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
        self.focused = focused;
    }

    pub fn begin_quit(&mut self) {
        self.quitting = true;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShutdownReport {
    pub completed_within_deadline: bool,
    pub elapsed: Duration,
}

/// Stops search, semantic worker, watcher, and checkpoints SQLite WAL within `deadline` (`W4-B01`).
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
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            match lower.as_str() {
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
                        Some(first) => {
                            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
                        }
                        None => String::new(),
                    }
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

struct TauriGlobalHotkeyBackend {
    app: tauri::AppHandle,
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
        let Ok(parsed) = Shortcut::from_str(shortcut) else {
            return Ok(());
        };
        let _ = self.app.global_shortcut().unregister(parsed);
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

    /// Registers the initial startup shortcut; on conflict leaves tray usable and returns `Err`.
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

/// Scrubs credentials, absolute file paths, and sensitive key=value fields from log output (`W4-B06`).
pub fn redact_log_message(raw: &str) -> String {
    let s1 = scrub_bearer_tokens(raw);
    let s2 = scrub_sk_keys(&s1);
    let s3 = scrub_sensitive_kvs(&s2);
    scrub_paths(&s3)
}

fn scrub_bearer_tokens(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = find_ascii_ci(rest, "bearer ") {
        out.push_str(&rest[..pos]);
        out.push_str("Bearer [REDACTED]");
        let after = &rest[pos + "bearer ".len()..];
        let token_len = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
            .unwrap_or(after.len());
        rest = &after[token_len..];
    }
    out.push_str(rest);
    out
}

fn scrub_sk_keys(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find("sk-") {
        let after = &rest[pos + 3..];
        let tok_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            .count();
        if tok_len >= 6 {
            out.push_str(&rest[..pos]);
            out.push_str("[REDACTED_KEY]");
            rest = &after[tok_len..];
        } else {
            out.push_str(&rest[..pos + 3]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn scrub_sensitive_kvs(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((pos, prefix_len)) = find_sensitive_kv(rest) {
        out.push_str(&rest[..pos + prefix_len]);
        out.push_str("[REDACTED]");
        let after = &rest[pos + prefix_len..];
        let val_len = skip_sensitive_value(after);
        rest = &after[val_len..];
    }
    out.push_str(rest);
    out
}

fn scrub_paths(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((pos, path_len)) = find_path_span(rest) {
        out.push_str(&rest[..pos]);
        out.push_str("[PATH_REDACTED]");
        rest = &rest[pos + path_len..];
    }
    out.push_str(rest);
    out
}

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle_lower.as_bytes();
    if n_bytes.is_empty() || h_bytes.len() < n_bytes.len() {
        return None;
    }
    for i in 0..=h_bytes.len() - n_bytes.len() {
        if h_bytes[i..i + n_bytes.len()]
            .iter()
            .zip(n_bytes.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(i);
        }
    }
    None
}

fn find_sensitive_kv(s: &str) -> Option<(usize, usize)> {
    const KEYS: [&str; 10] = [
        "api_key=",
        "apikey=",
        "token=",
        "password=",
        "secret=",
        "query=",
        "title=",
        "notes=",
        "clipboard=",
        "raw_response=",
    ];
    let mut best: Option<(usize, usize)> = None;
    for key in KEYS {
        if let Some(pos) = find_ascii_ci(s, key) {
            let boundary_ok = pos == 0
                || !s.as_bytes()[pos - 1].is_ascii_alphanumeric() && s.as_bytes()[pos - 1] != b'_';
            if boundary_ok && best.is_none_or(|(bpos, _)| pos < bpos) {
                best = Some((pos, key.len()));
            }
        }
    }
    best
}

fn skip_sensitive_value(after: &str) -> usize {
    if let Some(first) = after.chars().next() {
        if first == '"' || first == '\'' {
            let mut escaped = false;
            for (idx, ch) in after[first.len_utf8()..].char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                if ch == first {
                    return first.len_utf8() + idx + ch.len_utf8();
                }
            }
            return after.len();
        }
    }
    after
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '}'))
        .unwrap_or(after.len())
}

fn find_path_span(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        // Windows drive path: X:\... or X:/...
        if i + 2 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut end = i + 3;
            while end < bytes.len()
                && !bytes[end].is_ascii_whitespace()
                && !matches!(bytes[end], b'"' | b'\'' | b',' | b';' | b')')
            {
                end += 1;
            }
            return Some((i, end - i));
        }
        // POSIX home/user paths: /Users/... or /home/...
        for prefix in ["/Users/", "/home/"] {
            if s[i..].starts_with(prefix)
                && (i == 0
                    || bytes[i - 1].is_ascii_whitespace()
                    || matches!(bytes[i - 1], b'"' | b'\'' | b'='))
            {
                let mut end = i + prefix.len();
                while end < bytes.len()
                    && !bytes[end].is_ascii_whitespace()
                    && !matches!(bytes[end], b'"' | b'\'' | b',' | b';' | b')')
                {
                    end += 1;
                }
                return Some((i, end - i));
            }
        }
    }
    None
}

pub struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            buf: Vec::new(),
        }
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        if let Some(last_nl) = self.buf.iter().rposition(|b| *b == b'\n') {
            let chunk: Vec<u8> = self.buf.drain(..=last_nl).collect();
            let text = String::from_utf8_lossy(&chunk);
            let scrubbed = redact_log_message(&text);
            self.inner.write_all(scrubbed.as_bytes())?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let chunk = std::mem::take(&mut self.buf);
            let text = String::from_utf8_lossy(&chunk);
            let scrubbed = redact_log_message(&text);
            self.inner.write_all(scrubbed.as_bytes())?;
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

#[derive(Clone)]
pub struct SharedLogBuffer {
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl SharedLogBuffer {
    pub fn new() -> Self {
        Self {
            bytes: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn contents(&self) -> String {
        self.bytes
            .lock()
            .map(|g| String::from_utf8_lossy(&g).to_string())
            .unwrap_or_default()
    }
}

impl Default for SharedLogBuffer {
    fn default() -> Self {
        Self::new()
    }
}

pub struct SharedBufferHandle(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBufferHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut g) = self.0.lock() {
            g.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedLogBuffer {
    type Writer = RedactingWriter<SharedBufferHandle>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(SharedBufferHandle(Arc::clone(&self.bytes)))
    }
}

struct RedactingStderrMakeWriter;

impl<'a> MakeWriter<'a> for RedactingStderrMakeWriter {
    type Writer = RedactingWriter<io::Stderr>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(io::stderr())
    }
}

pub fn init_redacted_tracing() {
    TRACING_INIT.get_or_init(|| {
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(RedactingStderrMakeWriter)
            .with_ansi(false)
            .try_init();
    });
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

/// Persists non-secret user configuration (directories, exclusions, settings, semantic config) for corruption recovery (`design.md §4.5`).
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
    use std::io::Read;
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
                    drop(storage);
                }
            },
            Err(err) if err.code == ErrorCode::VersionMismatch => {
                return Err(err);
            }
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
                                    restored_dirs.insert(d.path.clone(), d.id);
                                }
                                Err(_) => {
                                    scanning_paused = true;
                                }
                            }
                        } else {
                            scanning_paused = true;
                        }
                    }
                    // Restore exclusions BEFORE any scan/outbound runs.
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

    fn record_startup_notice(&self, event: &AppNotificationEvent) {
        self.startup_notices.record(event);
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
        self.record_startup_notice(&event);
        let _ = self.app.emit("app-notification", event);
    }
}

impl SemanticEventSink for TauriEventSink {
    fn emit_semantic_progress(&self, event: SemanticProgressEvent) {
        let _ = self.app.emit("semantic-progress", event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.record_startup_notice(&event);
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
                let action = app
                    .try_state::<AppState>()
                    .and_then(|s| s.lifecycle.lock().ok().map(|mut l| l.on_show_requested()))
                    .unwrap_or(WindowAction::ShowAndFocus);
                apply_window_action(app, action);
            }
            "hide" => {
                let action = app
                    .try_state::<AppState>()
                    .and_then(|s| s.lifecycle.lock().ok().map(|mut l| l.on_hide_requested()))
                    .unwrap_or(WindowAction::Hide);
                apply_window_action(app, action);
            }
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
                let app = tray.app_handle();
                let action = app
                    .try_state::<AppState>()
                    .and_then(|s| s.lifecycle.lock().ok().map(|mut l| l.on_tray_toggle()))
                    .unwrap_or(WindowAction::ShowAndFocus);
                apply_window_action(app, action);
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
            let action = app
                .try_state::<AppState>()
                .and_then(|s| s.lifecycle.lock().ok().map(|mut l| l.on_second_instance()))
                .unwrap_or(WindowAction::ShowAndFocus);
            apply_window_action(app, action);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let action = app
                            .try_state::<AppState>()
                            .and_then(|s| {
                                s.lifecycle.lock().ok().map(|mut l| l.on_hotkey_triggered())
                            })
                            .unwrap_or(WindowAction::ShowAndFocus);
                        apply_window_action(app, action);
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
