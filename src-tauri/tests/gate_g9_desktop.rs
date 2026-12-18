use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use xmapseek_lib::desktop::locate::{
    default_locate_platform, ClipboardBackup, ClipboardProbe, LocateConfig, LocateCoordinator,
    LocatePlatform, MemoryFileOpener, ValidatedOpenTarget, WindowSnapshot,
};
use xmapseek_lib::dto::{ClipboardOutcome, LocateOutcome};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::{DesktopLifecycle, HotkeyCoordinator, MemoryHotkeyBackend, WindowAction};

#[derive(Default)]
struct G9PlatformState {
    seq: u32,
    clipboard: Option<String>,
    non_text: bool,
    windows: Vec<WindowSnapshot>,
    sent: Vec<&'static str>,
    drop_focus_at_step: Option<usize>,
    user_edit_at_step: Option<(usize, String)>,
}

struct G9HarnessPlatform {
    state: Mutex<G9PlatformState>,
}

impl G9HarnessPlatform {
    fn new(clipboard: Option<&str>, windows: Vec<WindowSnapshot>) -> Self {
        Self {
            state: Mutex::new(G9PlatformState {
                seq: 1,
                clipboard: clipboard.map(str::to_string),
                non_text: false,
                windows,
                sent: Vec::new(),
                drop_focus_at_step: None,
                user_edit_at_step: None,
            }),
        }
    }

    fn record_step(&self, label: &'static str) {
        let mut g = self.state.lock().unwrap();
        let step_idx = g.sent.len();
        g.sent.push(label);
        if g.drop_focus_at_step == Some(step_idx) {
            for w in &mut g.windows {
                w.is_foreground = false;
            }
        }
        if let Some((target_step, ref new_val)) = g.user_edit_at_step {
            if target_step == step_idx {
                g.clipboard = Some(new_val.clone());
                g.seq += 1;
            }
        }
    }
}

impl LocatePlatform for G9HarnessPlatform {
    fn is_windows(&self) -> bool {
        true
    }

    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        let g = self.state.lock().unwrap();
        let content = if g.non_text {
            ClipboardBackup::NonText
        } else if let Some(ref s) = g.clipboard {
            ClipboardBackup::Text(s.clone())
        } else {
            ClipboardBackup::Empty
        };
        Ok(ClipboardProbe {
            seq: g.seq,
            content,
        })
    }

    fn clipboard_seq(&self) -> u32 {
        self.state.lock().unwrap().seq
    }

    fn write_clipboard_text(&self, text: &str) -> Result<u32, AppError> {
        let mut g = self.state.lock().unwrap();
        g.clipboard = Some(text.to_string());
        g.seq += 1;
        Ok(g.seq)
    }

    fn clear_clipboard(&self) -> Result<(), AppError> {
        let mut g = self.state.lock().unwrap();
        g.clipboard = None;
        g.seq += 1;
        Ok(())
    }

    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        Ok(self.state.lock().unwrap().windows.clone())
    }

    fn send_ctrl_f(&self) -> Result<(), AppError> {
        self.record_step("Ctrl+F");
        Ok(())
    }

    fn send_ctrl_v(&self) -> Result<(), AppError> {
        self.record_step("Ctrl+V");
        Ok(())
    }

    fn send_enter(&self) -> Result<(), AppError> {
        self.record_step("Enter");
        Ok(())
    }

    fn sleep(&self, _dur: Duration) {}
}

fn fast_cfg() -> LocateConfig {
    LocateConfig {
        poll_interval: Duration::from_millis(1),
        poll_timeout: Duration::from_millis(4),
        ctrl_f_wait: Duration::from_millis(1),
        post_enter_wait: Duration::from_millis(1),
        restore_retry_window: Duration::from_millis(10),
        restore_retry_interval: Duration::from_millis(1),
    }
}

fn target() -> ValidatedOpenTarget {
    ValidatedOpenTarget {
        file_id: 7,
        canonical_path: PathBuf::from("C:/maps/Roadmap.xmind"),
        file_stem: "Roadmap".into(),
        topic_title: "Milestone Q4".into(),
        is_stale: false,
    }
}

#[test]
fn gate_g9_desktop_matrix_distinguishes_open_locate_and_clipboard_outcomes() {
    // 1. Tray / Hotkey / Esc lifecycle
    let hk_backend = std::sync::Arc::new(MemoryHotkeyBackend::new());
    let hk = HotkeyCoordinator::new(hk_backend);
    hk.init_startup("Alt+Space", None).unwrap();

    let mut lc = DesktopLifecycle::default();
    assert_eq!(lc.on_escape_pressed(), WindowAction::Hide);
    assert_eq!(lc.on_hotkey_triggered(), WindowAction::ShowAndFocus);
    assert_eq!(lc.on_tray_toggle(), WindowAction::Hide);

    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();

    // 2. Trusted unique foreground XMind window -> Sent + Restored
    let trusted = G9HarnessPlatform::new(
        Some("prior-clip"),
        vec![WindowSnapshot {
            id: 100,
            process_name: "XMind.exe".into(),
            title: "Roadmap.xmind".into(),
            is_foreground: true,
        }],
    );
    let r_ok = coord
        .open_and_locate(&opener, &trusted, None, &target(), true, &fast_cfg())
        .unwrap();
    assert_eq!(
        (r_ok.opened, r_ok.locate, r_ok.clipboard),
        (true, LocateOutcome::Sent, ClipboardOutcome::Restored)
    );
    assert_eq!(
        trusted.state.lock().unwrap().clipboard.as_deref(),
        Some("prior-clip")
    );

    // 3. Two same-name windows -> Aborted + Untouched + zero paste
    let dup = G9HarnessPlatform::new(
        Some("prior-clip"),
        vec![
            WindowSnapshot {
                id: 1,
                process_name: "XMind.exe".into(),
                title: "Roadmap.xmind".into(),
                is_foreground: true,
            },
            WindowSnapshot {
                id: 2,
                process_name: "XMind.exe".into(),
                title: "Roadmap - Copy.xmind".into(),
                is_foreground: false,
            },
        ],
    );
    let r_dup = coord
        .open_and_locate(&opener, &dup, None, &target(), true, &fast_cfg())
        .unwrap();
    assert_eq!(
        (r_dup.opened, r_dup.locate, r_dup.clipboard),
        (true, LocateOutcome::Aborted, ClipboardOutcome::Untouched)
    );
    assert!(dup.state.lock().unwrap().sent.is_empty());

    // 4. Focus loss after Ctrl+F -> Aborted + Restored (never Ctrl+V to wrong window)
    let blur = G9HarnessPlatform::new(
        Some("prior-clip"),
        vec![WindowSnapshot {
            id: 101,
            process_name: "XMind.exe".into(),
            title: "Roadmap.xmind".into(),
            is_foreground: true,
        }],
    );
    blur.state.lock().unwrap().drop_focus_at_step = Some(0);
    let r_blur = coord
        .open_and_locate(&opener, &blur, None, &target(), true, &fast_cfg())
        .unwrap();
    assert_eq!(
        (r_blur.opened, r_blur.locate, r_blur.clipboard),
        (true, LocateOutcome::Aborted, ClipboardOutcome::Restored)
    );
    assert_eq!(blur.state.lock().unwrap().sent, vec!["Ctrl+F"]);

    // 5. User modifies clipboard after Enter -> Sent + Changed (user content preserved)
    let user_edit = G9HarnessPlatform::new(
        Some("prior-clip"),
        vec![WindowSnapshot {
            id: 102,
            process_name: "XMind.exe".into(),
            title: "Roadmap.xmind".into(),
            is_foreground: true,
        }],
    );
    user_edit.state.lock().unwrap().user_edit_at_step = Some((2, "fresh-user-copy".into()));
    let r_changed = coord
        .open_and_locate(&opener, &user_edit, None, &target(), true, &fast_cfg())
        .unwrap();
    assert_eq!(
        (r_changed.opened, r_changed.locate, r_changed.clipboard),
        (true, LocateOutcome::Sent, ClipboardOutcome::Changed)
    );
    assert_eq!(
        user_edit.state.lock().unwrap().clipboard.as_deref(),
        Some("fresh-user-copy")
    );

    // 6. Open failure surfaces OPEN_FAILED
    opener.set_fail(true);
    let err = coord
        .open_and_locate(&opener, &trusted, None, &target(), false, &fast_cfg())
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::OpenFailed);
}

#[test]
#[ignore = "Requires interactive Windows desktop session for live clipboard and window enumeration"]
fn gate_g9_real_os_desktop_probe() {
    let plat = default_locate_platform();
    assert_eq!(plat.is_windows(), cfg!(target_os = "windows"));
    let seq_before = plat.clipboard_seq();
    let probe = plat.probe_clipboard().expect("probe live clipboard");
    assert_eq!(probe.seq, seq_before);
    let windows = plat
        .list_visible_windows()
        .expect("enumerate visible desktop windows");
    println!(
        "gate_g9_real_os_desktop_probe: is_windows={}, clipboard_seq={}, visible_windows={}",
        plat.is_windows(),
        seq_before,
        windows.len()
    );
}
