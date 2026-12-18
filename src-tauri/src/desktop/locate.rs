use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{
    AppNotificationEvent, ClipboardOutcome, Id, LocateOutcome, LocateResult, NotificationLevel,
};
use crate::error::{AppError, ErrorCode};
use crate::library::watcher::EventSink;

/// Abstraction for launching a validated local file path via OS file association.
pub trait FileOpener: Send + Sync {
    fn open_path(&self, path: &Path) -> Result<(), AppError>;
}

/// Production file opener delegating directly to OS file association without constructing shell strings.
#[derive(Debug, Default)]
pub struct SystemFileOpener;

impl FileOpener for SystemFileOpener {
    fn open_path(&self, path: &Path) -> Result<(), AppError> {
        open::that_detached(path).map_err(|_| {
            AppError::new(
                ErrorCode::OpenFailed,
                "Failed to open file with system handler",
            )
        })
    }
}

#[derive(Debug, Default)]
pub struct MemoryFileOpener {
    opened: Mutex<Vec<PathBuf>>,
    fail: std::sync::atomic::AtomicBool,
}

impl MemoryFileOpener {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn opened_paths(&self) -> Vec<PathBuf> {
        self.opened.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, std::sync::atomic::Ordering::SeqCst);
    }
}

impl FileOpener for MemoryFileOpener {
    fn open_path(&self, path: &Path) -> Result<(), AppError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::OpenFailed,
                "Simulated file open failure",
            ));
        }
        if let Ok(mut guard) = self.opened.lock() {
            guard.push(path.to_path_buf());
        }
        Ok(())
    }
}

/// Abstraction for revealing a validated local file path in the OS file manager.
pub trait FileRevealer: Send + Sync {
    fn reveal_path(&self, path: &Path) -> Result<(), AppError>;
}

/// Strips Windows `\\?\` or `\\?\UNC\` verbatim prefixes so Explorer `/select,` resolves cleanly.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// Builds a safe `/select,"<abs_path>"` argument for Windows `explorer.exe` (no shell).
pub fn build_windows_explorer_select_arg(path: &Path) -> Result<String, AppError> {
    let clean = strip_verbatim_prefix(path);
    let s = clean.to_string_lossy();
    if s.is_empty() || s.chars().any(|c| matches!(c, '"' | '\0' | '\r' | '\n')) {
        return Err(AppError::new(
            ErrorCode::OutOfScope,
            "Resolved path contains invalid characters",
        ));
    }
    Ok(format!("/select,\"{s}\""))
}

/// Production file revealer opening the OS file manager with the validated file selected.
#[derive(Debug, Default)]
pub struct SystemFileRevealer;

impl FileRevealer for SystemFileRevealer {
    fn reveal_path(&self, path: &Path) -> Result<(), AppError> {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let select_arg = build_windows_explorer_select_arg(path)?;
            std::process::Command::new("explorer.exe")
                .raw_arg(select_arg)
                .spawn()
                .map_err(|_| {
                    AppError::new(
                        ErrorCode::OpenFailed,
                        "Failed to reveal file in Windows Explorer",
                    )
                })?;
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let target = path.parent().unwrap_or(path);
            open::that_detached(target).map_err(|_| {
                AppError::new(
                    ErrorCode::OpenFailed,
                    "Failed to open parent directory in file manager",
                )
            })
        }
    }
}

#[derive(Debug, Default)]
pub struct MemoryFileRevealer {
    revealed: Mutex<Vec<PathBuf>>,
    fail: std::sync::atomic::AtomicBool,
}

impl MemoryFileRevealer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn revealed_paths(&self) -> Vec<PathBuf> {
        self.revealed.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, std::sync::atomic::Ordering::SeqCst);
    }
}

impl FileRevealer for MemoryFileRevealer {
    fn reveal_path(&self, path: &Path) -> Result<(), AppError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::OpenFailed,
                "Simulated file reveal failure",
            ));
        }
        if let Ok(mut guard) = self.revealed.lock() {
            guard.push(path.to_path_buf());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedFilePath {
    pub file_id: Id,
    pub canonical_path: PathBuf,
    pub file_stem: String,
    pub is_stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOpenTarget {
    pub file_id: Id,
    pub canonical_path: PathBuf,
    pub file_stem: String,
    pub topic_title: String,
    pub is_stale: bool,
}

/// Re-validates `file_id` against DB scope, exclusions, symlink rules, and disk existence.
pub fn resolve_and_validate_file_path(
    conn: &Connection,
    file_id: Id,
) -> Result<ValidatedFilePath, AppError> {
    let row = conn
        .query_row(
            "SELECT d.path, d.enabled, d.state, f.rel_path, f.file_stem, f.status, f.excluded
             FROM files f
             JOIN directories d ON d.id = f.dir_id
             WHERE f.id = ?1",
            params![file_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, i64>(6)?,
                ))
            },
        )
        .optional()?;

    let Some((dir_path_str, dir_enabled, dir_state, rel_path, file_stem, status, excluded)) = row
    else {
        return Err(AppError::not_found("File not found"));
    };

    if excluded != 0 || dir_enabled == 0 || dir_state == "offline" {
        return Err(AppError::not_found("File is excluded or offline"));
    }

    let rel_check = Path::new(&rel_path);
    for comp in rel_check.components() {
        match comp {
            Component::Normal(_) => {}
            _ => {
                return Err(AppError::new(
                    ErrorCode::OutOfScope,
                    "Relative file path escapes managed directory",
                ))
            }
        }
    }

    let dir_path = PathBuf::from(&dir_path_str);
    if !dir_path.exists() {
        return Err(AppError::not_found("Managed directory is unavailable"));
    }
    let canonical_dir = std::fs::canonicalize(&dir_path)?;

    let mut current = dir_path.clone();
    for segment in rel_path.split('/').filter(|s| !s.is_empty()) {
        current.push(segment);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(AppError::new(
                        ErrorCode::OutOfScope,
                        "Symbolic links are not permitted inside managed directories",
                    ));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(AppError::not_found("Target file does not exist on disk"));
            }
            Err(err) => return Err(AppError::from(err)),
        }
    }

    let meta = std::fs::metadata(&current)?;
    if !meta.is_file() {
        return Err(AppError::not_found("Target path is not a regular file"));
    }

    let canonical_target = std::fs::canonicalize(&current)?;
    if !canonical_target.starts_with(&canonical_dir) {
        return Err(AppError::new(
            ErrorCode::OutOfScope,
            "Resolved file path escapes managed directory",
        ));
    }

    Ok(ValidatedFilePath {
        file_id,
        canonical_path: canonical_target,
        file_stem,
        is_stale: status == "stale" || status == "failed",
    })
}

/// Re-validates `file_id` and `topic_id` against DB scope, exclusions, symlink rules, and disk existence.
pub fn resolve_and_validate_open_target(
    conn: &Connection,
    file_id: Id,
    topic_id: &str,
) -> Result<ValidatedOpenTarget, AppError> {
    let validated = resolve_and_validate_file_path(conn, file_id)?;

    let topic_title: Option<String> = conn
        .query_row(
            "SELECT title FROM topics WHERE file_id = ?1 AND topic_id = ?2",
            params![file_id, topic_id],
            |r| r.get(0),
        )
        .optional()?;

    let Some(topic_title) = topic_title else {
        return Err(AppError::not_found("Topic not found"));
    };

    Ok(ValidatedOpenTarget {
        file_id: validated.file_id,
        canonical_path: validated.canonical_path,
        file_stem: validated.file_stem,
        topic_title,
        is_stale: validated.is_stale,
    })
}

#[derive(Debug, Clone)]
pub struct LocateConfig {
    pub poll_interval: Duration,
    pub poll_timeout: Duration,
    pub ctrl_f_wait: Duration,
    pub post_enter_wait: Duration,
    pub restore_retry_window: Duration,
    pub restore_retry_interval: Duration,
}

impl Default for LocateConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(100),
            poll_timeout: Duration::from_secs(5),
            ctrl_f_wait: Duration::from_millis(150),
            post_enter_wait: Duration::from_millis(80),
            restore_retry_window: Duration::from_millis(500),
            restore_retry_interval: Duration::from_millis(50),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardBackup {
    Empty,
    Text(String),
    NonText,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardProbe {
    pub seq: u32,
    pub content: ClipboardBackup,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSnapshot {
    pub id: u64,
    pub process_name: String,
    pub title: String,
    pub is_foreground: bool,
}

/// Platform abstraction for clipboard sequence inspection, window enumeration, and keystrokes.
pub trait LocatePlatform: Send + Sync {
    fn is_windows(&self) -> bool;
    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError>;
    fn clipboard_seq(&self) -> u32;
    fn write_clipboard_text(&self, text: &str) -> Result<u32, AppError>;
    fn clear_clipboard(&self) -> Result<(), AppError>;
    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError>;
    fn send_ctrl_f(&self) -> Result<(), AppError>;
    fn send_ctrl_v(&self) -> Result<(), AppError>;
    fn send_enter(&self) -> Result<(), AppError>;
    fn sleep(&self, dur: Duration);
}

/// Serializes locate attempts so at most one window-locate workflow runs at a time.
#[derive(Debug, Default)]
pub struct LocateCoordinator {
    mutex: Mutex<()>,
}

impl LocateCoordinator {
    pub fn new() -> Self {
        Self {
            mutex: Mutex::new(()),
        }
    }

    pub fn open_and_locate(
        &self,
        opener: &dyn FileOpener,
        platform: &dyn LocatePlatform,
        sink: Option<&dyn EventSink>,
        target: &ValidatedOpenTarget,
        locate: bool,
        config: &LocateConfig,
    ) -> Result<LocateResult, AppError> {
        let _guard = self
            .mutex
            .lock()
            .map_err(|_| AppError::internal("Locate coordinator lock poisoned"))?;

        opener.open_path(&target.canonical_path)?;

        if target.is_stale {
            if let Some(s) = sink {
                s.emit_app_notification(AppNotificationEvent {
                    level: NotificationLevel::Warn,
                    code: "STALE_FILE".to_string(),
                    message: "File index is stale; opened file from disk".to_string(),
                });
            }
        }

        if !locate {
            return Ok(LocateResult {
                opened: true,
                locate: LocateOutcome::Skipped,
                clipboard: ClipboardOutcome::Untouched,
                reason: None,
            });
        }

        if !platform.is_windows() {
            return Ok(LocateResult {
                opened: true,
                locate: LocateOutcome::Unsupported,
                clipboard: ClipboardOutcome::Untouched,
                reason: Some("Auto-locate is only supported on Windows".to_string()),
            });
        }

        let probe = match platform.probe_clipboard() {
            Ok(p) => p,
            Err(_) => {
                return Ok(LocateResult {
                    opened: true,
                    locate: LocateOutcome::Aborted,
                    clipboard: ClipboardOutcome::Untouched,
                    reason: Some("Clipboard could not be read for backup".to_string()),
                });
            }
        };

        if probe.content == ClipboardBackup::NonText {
            return Ok(LocateResult {
                opened: true,
                locate: LocateOutcome::Aborted,
                clipboard: ClipboardOutcome::Untouched,
                reason: Some("Clipboard contains non-text data; skipped auto-locate".to_string()),
            });
        }

        let target_win_id = match wait_for_unique_xmind_window(platform, &target.file_stem, config)
        {
            Ok(id) => id,
            Err(reason) => {
                return Ok(LocateResult {
                    opened: true,
                    locate: LocateOutcome::Aborted,
                    clipboard: ClipboardOutcome::Untouched,
                    reason: Some(reason),
                });
            }
        };

        let written_seq = match platform.write_clipboard_text(&target.topic_title) {
            Ok(seq) => seq,
            Err(_) => {
                return Ok(LocateResult {
                    opened: true,
                    locate: LocateOutcome::Aborted,
                    clipboard: ClipboardOutcome::Untouched,
                    reason: Some("Failed to write search term to clipboard".to_string()),
                });
            }
        };

        // Run keystroke sequence; unified cleanup always executes afterwards.
        let (locate_outcome, reason) = run_keystroke_sequence(
            platform,
            target_win_id,
            &target.file_stem,
            written_seq,
            config,
        );

        let clipboard_outcome = restore_clipboard(platform, &probe.content, written_seq, config);

        if clipboard_outcome == ClipboardOutcome::RestoreFailed {
            if let Some(s) = sink {
                s.emit_app_notification(AppNotificationEvent {
                    level: NotificationLevel::Warn,
                    code: "CLIPBOARD_ERROR".to_string(),
                    message: "Failed to restore previous clipboard content".to_string(),
                });
            }
        }

        Ok(LocateResult {
            opened: true,
            locate: locate_outcome,
            clipboard: clipboard_outcome,
            reason,
        })
    }
}

pub fn is_xmind_process(process_name: &str) -> bool {
    let base = process_name
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty() && *segment != ".")
        .unwrap_or(process_name)
        .to_ascii_lowercase();
    base == "xmind.exe" || base == "xmind" || base.starts_with("xmind ")
}

pub fn window_title_matches_stem(title: &str, file_stem: &str) -> bool {
    if file_stem.is_empty() {
        return false;
    }
    title.to_lowercase().contains(&file_stem.to_lowercase())
}

fn find_matching_xmind_windows<'a>(
    windows: &'a [WindowSnapshot],
    file_stem: &str,
) -> Vec<&'a WindowSnapshot> {
    windows
        .iter()
        .filter(|w| {
            is_xmind_process(&w.process_name) && window_title_matches_stem(&w.title, file_stem)
        })
        .collect()
}

fn wait_for_unique_xmind_window(
    platform: &dyn LocatePlatform,
    file_stem: &str,
    config: &LocateConfig,
) -> Result<u64, String> {
    let deadline = Instant::now() + config.poll_timeout;
    loop {
        let windows = platform
            .list_visible_windows()
            .map_err(|_| "Failed to enumerate desktop windows".to_string())?;
        let matches = find_matching_xmind_windows(&windows, file_stem);

        if matches.len() > 1 {
            return Err("Multiple XMind windows match the file title".to_string());
        }
        if matches.len() == 1 && matches[0].is_foreground {
            return Ok(matches[0].id);
        }

        if Instant::now() >= deadline {
            return Err(
                "Target XMind window was not active in foreground within timeout".to_string(),
            );
        }
        platform.sleep(config.poll_interval);
    }
}

fn verify_target_foreground_and_clipboard(
    platform: &dyn LocatePlatform,
    target_win_id: u64,
    file_stem: &str,
    written_seq: u32,
) -> Result<(), String> {
    if platform.clipboard_seq() != written_seq {
        return Err("Clipboard was modified externally during auto-locate".to_string());
    }
    let windows = platform
        .list_visible_windows()
        .map_err(|_| "Failed to verify foreground window".to_string())?;
    let matches = find_matching_xmind_windows(&windows, file_stem);
    if matches.len() != 1 || matches[0].id != target_win_id || !matches[0].is_foreground {
        return Err("Target XMind window lost focus".to_string());
    }
    Ok(())
}

fn run_keystroke_sequence(
    platform: &dyn LocatePlatform,
    target_win_id: u64,
    file_stem: &str,
    written_seq: u32,
    config: &LocateConfig,
) -> (LocateOutcome, Option<String>) {
    if let Err(reason) =
        verify_target_foreground_and_clipboard(platform, target_win_id, file_stem, written_seq)
    {
        return (LocateOutcome::Aborted, Some(reason));
    }

    if platform.send_ctrl_f().is_err() {
        return (
            LocateOutcome::Aborted,
            Some("Failed to send Ctrl+F keystroke".to_string()),
        );
    }

    platform.sleep(config.ctrl_f_wait);

    if let Err(reason) =
        verify_target_foreground_and_clipboard(platform, target_win_id, file_stem, written_seq)
    {
        return (LocateOutcome::Aborted, Some(reason));
    }

    if platform.send_ctrl_v().is_err() {
        return (
            LocateOutcome::Aborted,
            Some("Failed to send Ctrl+V keystroke".to_string()),
        );
    }

    if let Err(reason) =
        verify_target_foreground_and_clipboard(platform, target_win_id, file_stem, written_seq)
    {
        return (LocateOutcome::Aborted, Some(reason));
    }

    if platform.send_enter().is_err() {
        return (
            LocateOutcome::Aborted,
            Some("Failed to send Enter keystroke".to_string()),
        );
    }

    platform.sleep(config.post_enter_wait);
    (LocateOutcome::Sent, None)
}

fn restore_clipboard(
    platform: &dyn LocatePlatform,
    backup: &ClipboardBackup,
    written_seq: u32,
    config: &LocateConfig,
) -> ClipboardOutcome {
    if platform.clipboard_seq() != written_seq {
        return ClipboardOutcome::Changed;
    }

    let deadline = Instant::now() + config.restore_retry_window;
    loop {
        if platform.clipboard_seq() != written_seq {
            return ClipboardOutcome::Changed;
        }

        let attempt = match backup {
            ClipboardBackup::Empty => platform.clear_clipboard(),
            ClipboardBackup::Text(text) => platform.write_clipboard_text(text).map(|_| ()),
            ClipboardBackup::NonText => return ClipboardOutcome::Untouched,
        };

        if attempt.is_ok() {
            return ClipboardOutcome::Restored;
        }

        if Instant::now() >= deadline {
            return ClipboardOutcome::RestoreFailed;
        }
        platform.sleep(config.restore_retry_interval);
    }
}

#[cfg(target_os = "windows")]
pub struct WindowsLocatePlatform;

#[cfg(target_os = "windows")]
impl WindowsLocatePlatform {
    fn has_non_text_clipboard_format() -> bool {
        use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
        const CF_BITMAP: u32 = 2;
        const CF_DIB: u32 = 8;
        const CF_HDROP: u32 = 15;
        const CF_DIBV5: u32 = 17;
        unsafe {
            IsClipboardFormatAvailable(CF_BITMAP).is_ok()
                || IsClipboardFormatAvailable(CF_DIB).is_ok()
                || IsClipboardFormatAvailable(CF_DIBV5).is_ok()
                || IsClipboardFormatAvailable(CF_HDROP).is_ok()
        }
    }

    fn count_clipboard_formats() -> i32 {
        use windows::Win32::System::DataExchange::CountClipboardFormats;
        unsafe { CountClipboardFormats() }
    }
}

#[cfg(target_os = "windows")]
impl LocatePlatform for WindowsLocatePlatform {
    fn is_windows(&self) -> bool {
        true
    }

    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        let seq = self.clipboard_seq();
        if Self::count_clipboard_formats() == 0 {
            return Ok(ClipboardProbe {
                seq,
                content: ClipboardBackup::Empty,
            });
        }
        if Self::has_non_text_clipboard_format() {
            return Ok(ClipboardProbe {
                seq,
                content: ClipboardBackup::NonText,
            });
        }

        let mut cb = arboard::Clipboard::new().map_err(|_| {
            AppError::new(ErrorCode::ClipboardError, "Failed to open system clipboard")
        })?;
        match cb.get_text() {
            Ok(text) => Ok(ClipboardProbe {
                seq,
                content: ClipboardBackup::Text(text),
            }),
            Err(arboard::Error::ContentNotAvailable) => {
                if Self::count_clipboard_formats() == 0 {
                    Ok(ClipboardProbe {
                        seq,
                        content: ClipboardBackup::Empty,
                    })
                } else {
                    Ok(ClipboardProbe {
                        seq,
                        content: ClipboardBackup::NonText,
                    })
                }
            }
            Err(_) => Ok(ClipboardProbe {
                seq,
                content: ClipboardBackup::NonText,
            }),
        }
    }

    fn clipboard_seq(&self) -> u32 {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
        unsafe { GetClipboardSequenceNumber() }
    }

    fn write_clipboard_text(&self, text: &str) -> Result<u32, AppError> {
        let mut cb = arboard::Clipboard::new().map_err(|_| {
            AppError::new(ErrorCode::ClipboardError, "Failed to open system clipboard")
        })?;
        cb.set_text(text.to_string()).map_err(|_| {
            AppError::new(ErrorCode::ClipboardError, "Failed to write clipboard text")
        })?;
        Ok(self.clipboard_seq())
    }

    fn clear_clipboard(&self) -> Result<(), AppError> {
        let mut cb = arboard::Clipboard::new().map_err(|_| {
            AppError::new(ErrorCode::ClipboardError, "Failed to open system clipboard")
        })?;
        cb.clear()
            .map_err(|_| AppError::new(ErrorCode::ClipboardError, "Failed to clear clipboard"))
    }

    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
        use windows::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW,
            GetWindowThreadProcessId, IsWindowVisible,
        };

        struct EnumCtx {
            fg: HWND,
            out: Vec<WindowSnapshot>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut EnumCtx);
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return BOOL(1);
            }
            let mut title_buf = vec![0u16; (len as usize) + 1];
            let copied = GetWindowTextW(hwnd, &mut title_buf);
            if copied <= 0 {
                return BOOL(1);
            }
            let title = String::from_utf16_lossy(&title_buf[..copied as usize]);

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let mut process_name = String::new();
            if pid != 0 {
                if let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut path_buf = vec![0u16; 1024];
                    let mut size = path_buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        handle,
                        PROCESS_NAME_FORMAT(0),
                        windows::core::PWSTR(path_buf.as_mut_ptr()),
                        &mut size,
                    )
                    .is_ok()
                    {
                        process_name = String::from_utf16_lossy(&path_buf[..size as usize]);
                    }
                    let _ = CloseHandle(handle);
                }
            }

            ctx.out.push(WindowSnapshot {
                id: hwnd.0 as usize as u64,
                process_name,
                title,
                is_foreground: hwnd == ctx.fg,
            });
            BOOL(1)
        }

        let mut ctx = EnumCtx {
            fg: unsafe { GetForegroundWindow() },
            out: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
        }
        Ok(ctx.out)
    }

    fn send_ctrl_f(&self) -> Result<(), AppError> {
        send_ctrl_key('f')
    }

    fn send_ctrl_v(&self) -> Result<(), AppError> {
        send_ctrl_key('v')
    }

    fn send_enter(&self) -> Result<(), AppError> {
        use enigo::{Direction, Enigo, Key, Keyboard, Settings};
        let mut enigo = Enigo::new(&Settings::default())
            .map_err(|_| AppError::internal("Failed to initialize keyboard simulator"))?;
        enigo
            .key(Key::Return, Direction::Click)
            .map_err(|_| AppError::internal("Failed to simulate Enter key"))
    }

    fn sleep(&self, dur: Duration) {
        std::thread::sleep(dur);
    }
}

#[cfg(target_os = "windows")]
fn send_ctrl_key(ch: char) -> Result<(), AppError> {
    use enigo::{Direction, Enigo, Key, Keyboard, Settings};
    let mut enigo = Enigo::new(&Settings::default())
        .map_err(|_| AppError::internal("Failed to initialize keyboard simulator"))?;
    enigo
        .key(Key::Control, Direction::Press)
        .map_err(|_| AppError::internal("Failed to press Control key"))?;
    let click_res = enigo.key(Key::Unicode(ch), Direction::Click);
    let release_res = enigo.key(Key::Control, Direction::Release);
    if click_res.is_err() || release_res.is_err() {
        return Err(AppError::internal("Failed to simulate Ctrl shortcut"));
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub struct UnsupportedLocatePlatform;

#[cfg(not(target_os = "windows"))]
impl LocatePlatform for UnsupportedLocatePlatform {
    fn is_windows(&self) -> bool {
        false
    }
    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        Err(AppError::internal("Locate unsupported on non-Windows"))
    }
    fn clipboard_seq(&self) -> u32 {
        0
    }
    fn write_clipboard_text(&self, _text: &str) -> Result<u32, AppError> {
        Err(AppError::internal("Locate unsupported on non-Windows"))
    }
    fn clear_clipboard(&self) -> Result<(), AppError> {
        Err(AppError::internal("Locate unsupported on non-Windows"))
    }
    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        Ok(Vec::new())
    }
    fn send_ctrl_f(&self) -> Result<(), AppError> {
        Ok(())
    }
    fn send_ctrl_v(&self) -> Result<(), AppError> {
        Ok(())
    }
    fn send_enter(&self) -> Result<(), AppError> {
        Ok(())
    }
    fn sleep(&self, dur: Duration) {
        std::thread::sleep(dur);
    }
}

pub fn default_locate_platform() -> Box<dyn LocatePlatform> {
    #[cfg(target_os = "windows")]
    {
        Box::new(WindowsLocatePlatform)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Box::new(UnsupportedLocatePlatform)
    }
}
