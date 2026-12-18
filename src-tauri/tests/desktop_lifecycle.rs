mod fixtures;

use std::sync::Arc;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::watcher::{LibraryWatcher, NoopEventSink, WatcherConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{graceful_shutdown_with_deadline, DesktopLifecycle, WindowAction};

#[test]
fn lifecycle_hide_on_close_esc_second_instance_and_tray_toggle() {
    let mut lc = DesktopLifecycle::default();
    assert!(lc.visible);
    assert!(lc.focused);

    // Close button hides instead of quitting
    assert_eq!(lc.on_close_requested(), WindowAction::HidePreventClose);
    assert!(!lc.visible);
    assert!(!lc.focused);

    // Second instance restores and focuses window
    assert_eq!(lc.on_second_instance(), WindowAction::ShowAndFocus);
    assert!(lc.visible);
    assert!(lc.focused);

    // Esc hides visible window; second Esc is a no-op
    assert_eq!(lc.on_escape_pressed(), WindowAction::Hide);
    assert!(!lc.visible);
    assert_eq!(lc.on_escape_pressed(), WindowAction::Noop);

    // Hotkey shows when hidden, hides when visible & focused
    assert_eq!(lc.on_hotkey_triggered(), WindowAction::ShowAndFocus);
    assert_eq!(lc.on_hotkey_triggered(), WindowAction::Hide);

    // Tray toggle cycles hidden -> visible -> hidden
    assert_eq!(lc.on_tray_toggle(), WindowAction::ShowAndFocus);
    assert_eq!(lc.on_tray_toggle(), WindowAction::Hide);

    // Quit allows window close
    lc.begin_quit();
    assert_eq!(lc.on_close_requested(), WindowAction::AllowClose);
    assert_eq!(lc.on_hotkey_triggered(), WindowAction::Noop);
}

#[test]
fn graceful_shutdown_stops_tasks_and_checkpoints_db_within_3s() {
    let ws = temp_workspace("xms_desktop_shutdown");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("a.xmind"),
        &[("s1", "Main", FixtureTopic::simple("root", "Root"))],
    );

    let db_path = ws.join("app.db");
    let storage = Storage::open(&db_path).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();

    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig::default(),
            Arc::new(NoopEventSink),
        )
        .unwrap(),
    );
    watcher.watch_and_scan_directory(dir.id).unwrap();

    let semantic = Arc::new(
        SemanticManager::new(
            storage.clone(),
            ws.join("models"),
            Arc::new(NoopManagerSink),
        )
        .unwrap(),
    );

    let cancel = SearchCancellation::new();
    let token = cancel.next_token();
    assert!(!token.is_cancelled());

    let report = graceful_shutdown_with_deadline(
        &watcher,
        &semantic,
        &cancel,
        &storage,
        Duration::from_secs(3),
    );
    assert!(report.completed_within_deadline);
    assert!(report.elapsed < Duration::from_secs(3));
    assert!(token.is_cancelled());

    let _ = std::fs::remove_dir_all(&ws);
}
