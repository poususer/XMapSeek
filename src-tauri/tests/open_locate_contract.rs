mod fixtures;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use serde_json::Value;
use xmapseek_lib::commands::library::add_exclusion_impl;
use xmapseek_lib::commands::tree::{open_file_and_locate_impl, reveal_in_file_manager_impl};
use xmapseek_lib::desktop::locate::{
    build_windows_explorer_select_arg, strip_verbatim_prefix, ClipboardBackup, ClipboardProbe,
    LocateConfig, LocateCoordinator, LocatePlatform, MemoryFileOpener, MemoryFileRevealer,
    WindowSnapshot,
};
use xmapseek_lib::dto::{
    AppNotificationEvent, ClipboardOutcome, ExclusionKind, FilesChangedEvent,
    IndexingProgressEvent, LocateOutcome,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::library::watcher::EventSink;
use xmapseek_lib::storage::files::{list_files_by_dir, mark_file_status};
use xmapseek_lib::storage::Storage;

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

struct StubPlatform {
    is_windows: bool,
}

impl LocatePlatform for StubPlatform {
    fn is_windows(&self) -> bool {
        self.is_windows
    }
    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        Ok(ClipboardProbe {
            seq: 1,
            content: ClipboardBackup::Empty,
        })
    }
    fn clipboard_seq(&self) -> u32 {
        1
    }
    fn write_clipboard_text(&self, _text: &str) -> Result<u32, AppError> {
        Ok(2)
    }
    fn clear_clipboard(&self) -> Result<(), AppError> {
        Ok(())
    }
    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        Ok(vec![])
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
    fn sleep(&self, _dur: Duration) {}
}

#[test]
fn open_file_and_locate_revalidates_scope_exclusions_and_stale_files() {
    let ws = temp_workspace("xms_open_contract");
    let maps = ws.join("maps");
    let file_path = maps.join("sub/demo.xmind");
    write_xmind_file(
        &file_path,
        &[("s1", "Main", FixtureTopic::simple("root", "Root"))],
    );

    let storage = Storage::open(&ws.join("open.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
    let file = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();
    let plat = StubPlatform { is_windows: false };
    let cfg = LocateConfig::default();

    // locate=false -> opened & Skipped
    let res = open_file_and_locate_impl(
        &storage, &coord, &opener, &plat, None, file.id, "root", false, &cfg,
    )
    .unwrap();
    assert!(res.opened);
    assert_eq!(res.locate, LocateOutcome::Skipped);
    assert_eq!(res.clipboard, ClipboardOutcome::Untouched);
    assert_eq!(opener.opened_paths().len(), 1);

    // locate=true on non-Windows -> opened & Unsupported
    let res_non_win = open_file_and_locate_impl(
        &storage, &coord, &opener, &plat, None, file.id, "root", true, &cfg,
    )
    .unwrap();
    assert!(res_non_win.opened);
    assert_eq!(res_non_win.locate, LocateOutcome::Unsupported);

    // Stale file emits STALE_FILE warning notification
    storage
        .write(|conn| {
            mark_file_status(conn, file.id, "stale", Some("PARSE_FAILED"))?;
            Ok(())
        })
        .unwrap();
    let sink = CaptureSink::default();
    let _ = open_file_and_locate_impl(
        &storage,
        &coord,
        &opener,
        &plat,
        Some(&sink),
        file.id,
        "root",
        false,
        &cfg,
    )
    .unwrap();
    assert_eq!(sink.notifications.lock().unwrap()[0].code, "STALE_FILE");

    // Excluded file -> NOT_FOUND and never opened
    add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "sub".into()).unwrap();
    let count_before = opener.opened_paths().len();
    let err = open_file_and_locate_impl(
        &storage, &coord, &opener, &plat, None, file.id, "root", false, &cfg,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(opener.opened_paths().len(), count_before);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn capability_and_csp_audit_enforce_minimal_frontend_permissions() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let cap_raw = std::fs::read_to_string(manifest_dir.join("capabilities/default.json")).unwrap();
    let cap: Value = serde_json::from_str(&cap_raw).unwrap();
    let perms: Vec<String> = cap["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    assert!(perms.contains(&"core:default".to_string()));
    assert!(perms.contains(&"dialog:allow-open".to_string()));
    assert!(perms.contains(&"core:window:allow-hide".to_string()));
    for p in &perms {
        assert!(!p.starts_with("shell:"), "forbidden shell permission: {p}");
        assert!(!p.starts_with("fs:"), "forbidden fs permission: {p}");
        assert!(
            !p.starts_with("opener:"),
            "forbidden opener permission: {p}"
        );
    }

    let conf_raw = std::fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
    let conf: Value = serde_json::from_str(&conf_raw).unwrap();
    let csp = conf["app"]["security"]["csp"].as_str().unwrap();
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("script-src 'self'"));
    assert!(csp.contains("connect-src 'self'"));
    assert!(csp.contains("object-src 'none'"));
    assert!(!csp.contains("unsafe-eval"));
    assert!(!csp.contains("http:"));
    assert!(!csp.contains("https:"));
}

#[test]
fn reveal_in_file_manager_enforces_whitelist_exclusions_and_safe_explorer_args() {
    let ws = temp_workspace("xms_reveal_security");
    let maps = ws.join("maps");
    let file_path = maps.join("sub/team plan.xmind");
    write_xmind_file(
        &file_path,
        &[("s1", "Main", FixtureTopic::simple("root", "Root"))],
    );

    let storage = Storage::open(&ws.join("reveal.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
    let file = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();

    let revealer = MemoryFileRevealer::new();

    // 1. Unknown file_id -> NotFound and nothing revealed
    let missing_err = reveal_in_file_manager_impl(&storage, &revealer, 999_999).unwrap_err();
    assert_eq!(missing_err.code, ErrorCode::NotFound);
    assert!(revealer.revealed_paths().is_empty());

    // 2. Valid indexed file -> reveals canonical path inside managed dir
    reveal_in_file_manager_impl(&storage, &revealer, file.id).unwrap();
    let revealed = revealer.revealed_paths();
    assert_eq!(revealed.len(), 1);
    assert_eq!(revealed[0], std::fs::canonicalize(&file_path).unwrap());

    // 3. Excluded file -> NotFound and nothing revealed
    add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "sub".into()).unwrap();
    let excluded_err = reveal_in_file_manager_impl(&storage, &revealer, file.id).unwrap_err();
    assert_eq!(excluded_err.code, ErrorCode::NotFound);
    assert_eq!(revealer.revealed_paths().len(), 1);

    // 4. Traversal rel_path injected into DB -> OutOfScope
    storage
        .write(|conn| {
            conn.execute(
                "UPDATE files SET excluded = 0, rel_path = '../outside.xmind' WHERE id = ?1",
                rusqlite::params![file.id],
            )?;
            Ok(())
        })
        .unwrap();
    let traversal_err = reveal_in_file_manager_impl(&storage, &revealer, file.id).unwrap_err();
    assert_eq!(traversal_err.code, ErrorCode::OutOfScope);
    assert_eq!(revealer.revealed_paths().len(), 1);

    // 5. Safe explorer.exe /select,"<abs_path>" formatting strips \\?\ and rejects quotes/newlines
    assert_eq!(
        strip_verbatim_prefix(std::path::Path::new(r"\\?\C:\maps\sub\demo.xmind")),
        PathBuf::from(r"C:\maps\sub\demo.xmind")
    );
    assert_eq!(
        strip_verbatim_prefix(std::path::Path::new(r"\\?\UNC\server\share\demo.xmind")),
        PathBuf::from(r"\\server\share\demo.xmind")
    );
    assert_eq!(
        build_windows_explorer_select_arg(std::path::Path::new(r"\\?\C:\maps\sub\team plan.xmind"))
            .unwrap(),
        r#"/select,"C:\maps\sub\team plan.xmind""#
    );
    assert_eq!(
        build_windows_explorer_select_arg(std::path::Path::new("C:\\bad\"path.xmind"))
            .unwrap_err()
            .code,
        ErrorCode::OutOfScope
    );

    let _ = std::fs::remove_dir_all(&ws);
}
