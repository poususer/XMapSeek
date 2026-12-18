use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use xmapseek_lib::desktop::locate::{
    ClipboardBackup, ClipboardProbe, LocateConfig, LocateCoordinator, LocatePlatform,
    MemoryFileOpener, ValidatedOpenTarget, WindowSnapshot,
};
use xmapseek_lib::dto::{
    AppNotificationEvent, ClipboardOutcome, FilesChangedEvent, IndexingProgressEvent, LocateOutcome,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::watcher::EventSink;

#[derive(Default)]
struct CaptureSink {
    notifications: Mutex<Vec<AppNotificationEvent>>,
}

impl EventSink for CaptureSink {
    fn emit_indexing_progress(&self, _: IndexingProgressEvent) {}
    fn emit_files_changed(&self, _: FilesChangedEvent) {}
    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.notifications.lock().unwrap().push(event);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SentKey {
    CtrlF,
    CtrlV,
    Enter,
}

struct MockPlatformState {
    is_windows: bool,
    clipboard_seq: u32,
    clipboard: ClipboardBackup,
    windows: Vec<WindowSnapshot>,
    sent_keys: Vec<SentKey>,
    fail_restore_remaining: u32,
    initial_write_done: bool,
    lose_focus_after_ctrl_f: bool,
    user_overwrite_after_ctrl_f: Option<String>,
    user_overwrite_after_enter: Option<String>,
}

struct MockLocatePlatform {
    state: Mutex<MockPlatformState>,
}

impl MockLocatePlatform {
    fn new(windows: Vec<WindowSnapshot>, clipboard: ClipboardBackup) -> Self {
        Self {
            state: Mutex::new(MockPlatformState {
                is_windows: true,
                clipboard_seq: 10,
                clipboard,
                windows,
                sent_keys: Vec::new(),
                fail_restore_remaining: 0,
                initial_write_done: false,
                lose_focus_after_ctrl_f: false,
                user_overwrite_after_ctrl_f: None,
                user_overwrite_after_enter: None,
            }),
        }
    }
}

impl LocatePlatform for MockLocatePlatform {
    fn is_windows(&self) -> bool {
        self.state.lock().unwrap().is_windows
    }

    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        let g = self.state.lock().unwrap();
        Ok(ClipboardProbe {
            seq: g.clipboard_seq,
            content: g.clipboard.clone(),
        })
    }

    fn clipboard_seq(&self) -> u32 {
        self.state.lock().unwrap().clipboard_seq
    }

    fn write_clipboard_text(&self, text: &str) -> Result<u32, AppError> {
        let mut g = self.state.lock().unwrap();
        if g.initial_write_done && g.fail_restore_remaining > 0 {
            g.fail_restore_remaining -= 1;
            return Err(AppError::new(
                ErrorCode::ClipboardError,
                "Simulated clipboard busy",
            ));
        }
        g.initial_write_done = true;
        g.clipboard = ClipboardBackup::Text(text.to_string());
        g.clipboard_seq += 1;
        Ok(g.clipboard_seq)
    }

    fn clear_clipboard(&self) -> Result<(), AppError> {
        let mut g = self.state.lock().unwrap();
        if g.fail_restore_remaining > 0 {
            g.fail_restore_remaining -= 1;
            return Err(AppError::new(
                ErrorCode::ClipboardError,
                "Simulated clipboard busy",
            ));
        }
        g.clipboard = ClipboardBackup::Empty;
        g.clipboard_seq += 1;
        Ok(())
    }

    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        Ok(self.state.lock().unwrap().windows.clone())
    }

    fn send_ctrl_f(&self) -> Result<(), AppError> {
        let mut g = self.state.lock().unwrap();
        g.sent_keys.push(SentKey::CtrlF);
        if g.lose_focus_after_ctrl_f {
            for w in &mut g.windows {
                w.is_foreground = false;
            }
        }
        if let Some(new_clip) = g.user_overwrite_after_ctrl_f.take() {
            g.clipboard = ClipboardBackup::Text(new_clip);
            g.clipboard_seq += 1;
        }
        Ok(())
    }

    fn send_ctrl_v(&self) -> Result<(), AppError> {
        self.state.lock().unwrap().sent_keys.push(SentKey::CtrlV);
        Ok(())
    }

    fn send_enter(&self) -> Result<(), AppError> {
        let mut g = self.state.lock().unwrap();
        g.sent_keys.push(SentKey::Enter);
        if let Some(new_clip) = g.user_overwrite_after_enter.take() {
            g.clipboard = ClipboardBackup::Text(new_clip);
            g.clipboard_seq += 1;
        }
        Ok(())
    }

    fn sleep(&self, _dur: Duration) {}
}

fn fast_config() -> LocateConfig {
    LocateConfig {
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_millis(5),
        ctrl_f_wait: Duration::from_millis(1),
        post_enter_wait: Duration::from_millis(1),
        restore_retry_window: Duration::from_millis(20),
        restore_retry_interval: Duration::from_millis(1),
    }
}

fn sample_target() -> ValidatedOpenTarget {
    ValidatedOpenTarget {
        file_id: 1,
        canonical_path: PathBuf::from("C:/maps/Architecture.xmind"),
        file_stem: "Architecture".into(),
        topic_title: "Target Topic".into(),
        is_stale: false,
    }
}

fn xmind_fg_window(id: u64, title: &str) -> WindowSnapshot {
    WindowSnapshot {
        id,
        process_name: "C:\\Program Files\\XMind\\XMind.exe".into(),
        title: title.into(),
        is_foreground: true,
    }
}

#[test]
fn locate_happy_path_sends_sequence_and_restores_clipboard() {
    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();
    let plat = MockLocatePlatform::new(
        vec![xmind_fg_window(1, "Architecture.xmind - XMind")],
        ClipboardBackup::Text("original clip".into()),
    );

    let res = coord
        .open_and_locate(&opener, &plat, None, &sample_target(), true, &fast_config())
        .unwrap();

    assert!(res.opened);
    assert_eq!(res.locate, LocateOutcome::Sent);
    assert_eq!(res.clipboard, ClipboardOutcome::Restored);
    let g = plat.state.lock().unwrap();
    assert_eq!(
        g.sent_keys,
        vec![SentKey::CtrlF, SentKey::CtrlV, SentKey::Enter]
    );
    assert_eq!(g.clipboard, ClipboardBackup::Text("original clip".into()));
}

#[test]
fn locate_aborts_on_non_text_clipboard_and_duplicate_windows() {
    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();

    // Non-text clipboard
    let plat_img = MockLocatePlatform::new(
        vec![xmind_fg_window(1, "Architecture.xmind - XMind")],
        ClipboardBackup::NonText,
    );
    let r1 = coord
        .open_and_locate(
            &opener,
            &plat_img,
            None,
            &sample_target(),
            true,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(r1.locate, LocateOutcome::Aborted);
    assert_eq!(r1.clipboard, ClipboardOutcome::Untouched);
    assert!(plat_img.state.lock().unwrap().sent_keys.is_empty());

    // Duplicate matching XMind windows
    let plat_dup = MockLocatePlatform::new(
        vec![
            xmind_fg_window(1, "Architecture.xmind - XMind"),
            WindowSnapshot {
                id: 2,
                process_name: "XMind.exe".into(),
                title: "Architecture Backup.xmind".into(),
                is_foreground: false,
            },
        ],
        ClipboardBackup::Empty,
    );
    let r2 = coord
        .open_and_locate(
            &opener,
            &plat_dup,
            None,
            &sample_target(),
            true,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(r2.locate, LocateOutcome::Aborted);
    assert_eq!(r2.clipboard, ClipboardOutcome::Untouched);
    assert!(plat_dup.state.lock().unwrap().sent_keys.is_empty());
}

#[test]
fn locate_aborts_on_focus_loss_and_preserves_user_clipboard_changes() {
    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();

    // Focus lost after Ctrl+F -> abort Ctrl+V/Enter and restore original clipboard
    let plat_blur = MockLocatePlatform::new(
        vec![xmind_fg_window(1, "Architecture.xmind - XMind")],
        ClipboardBackup::Text("keep me".into()),
    );
    plat_blur.state.lock().unwrap().lose_focus_after_ctrl_f = true;
    let r1 = coord
        .open_and_locate(
            &opener,
            &plat_blur,
            None,
            &sample_target(),
            true,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(r1.locate, LocateOutcome::Aborted);
    assert_eq!(r1.clipboard, ClipboardOutcome::Restored);
    {
        let g = plat_blur.state.lock().unwrap();
        assert_eq!(g.sent_keys, vec![SentKey::CtrlF]);
        assert_eq!(g.clipboard, ClipboardBackup::Text("keep me".into()));
    }

    // User overwrote clipboard after Ctrl+F -> abort Ctrl+V/Enter and do NOT overwrite user clipboard
    let plat_user = MockLocatePlatform::new(
        vec![xmind_fg_window(1, "Architecture.xmind - XMind")],
        ClipboardBackup::Text("old".into()),
    );
    plat_user.state.lock().unwrap().user_overwrite_after_ctrl_f = Some("user copied this!".into());
    let r2 = coord
        .open_and_locate(
            &opener,
            &plat_user,
            None,
            &sample_target(),
            true,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(r2.locate, LocateOutcome::Aborted);
    assert_eq!(r2.clipboard, ClipboardOutcome::Changed);
    {
        let g = plat_user.state.lock().unwrap();
        assert_eq!(g.sent_keys, vec![SentKey::CtrlF]);
        assert_eq!(
            g.clipboard,
            ClipboardBackup::Text("user copied this!".into())
        );
    }

    // Restore failure emits warning notification and returns RestoreFailed
    let plat_fail = MockLocatePlatform::new(
        vec![xmind_fg_window(1, "Architecture.xmind - XMind")],
        ClipboardBackup::Text("old".into()),
    );
    plat_fail.state.lock().unwrap().fail_restore_remaining = u32::MAX;
    let sink = CaptureSink::default();
    let r3 = coord
        .open_and_locate(
            &opener,
            &plat_fail,
            Some(&sink),
            &sample_target(),
            true,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(r3.locate, LocateOutcome::Sent);
    assert_eq!(r3.clipboard, ClipboardOutcome::RestoreFailed);
    assert_eq!(sink.notifications.lock().unwrap().len(), 1);
}

#[test]
fn locate_skipped_and_non_windows_unsupported() {
    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();
    let plat = MockLocatePlatform::new(vec![], ClipboardBackup::Empty);

    let skipped = coord
        .open_and_locate(
            &opener,
            &plat,
            None,
            &sample_target(),
            false,
            &fast_config(),
        )
        .unwrap();
    assert_eq!(skipped.locate, LocateOutcome::Skipped);
    assert_eq!(skipped.clipboard, ClipboardOutcome::Untouched);

    plat.state.lock().unwrap().is_windows = false;
    let unsupported = coord
        .open_and_locate(&opener, &plat, None, &sample_target(), true, &fast_config())
        .unwrap();
    assert_eq!(unsupported.locate, LocateOutcome::Unsupported);
    assert_eq!(unsupported.clipboard, ClipboardOutcome::Untouched);
}
