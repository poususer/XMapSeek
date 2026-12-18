mod fixtures;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fixtures::{build_xmind_json_bytes, temp_workspace, write_xmind_file, FixtureTopic};
use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{Event, EventKind};
use xmapseek_lib::commands::library::{
    remove_directory_impl, rescan_directory_impl, toggle_directory_impl,
};
use xmapseek_lib::dto::{
    AppNotificationEvent, DirectoryState, FilesChangedEvent, IndexingProgressEvent, IndexingState,
};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::ScannerConfig;
use xmapseek_lib::library::watcher::{
    notify_error_kind, DirWatcherBackend, EventSink, LibraryWatcher, WatcherConfig,
};
use xmapseek_lib::storage::directories::{get_directory, set_directory_enabled};
use xmapseek_lib::storage::files::get_file_by_key;
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

#[derive(Default)]
struct RecordingSink {
    progress: Mutex<Vec<IndexingProgressEvent>>,
    files_changed: Mutex<Vec<FilesChangedEvent>>,
    notifications: Mutex<Vec<AppNotificationEvent>>,
}

impl EventSink for RecordingSink {
    fn emit_indexing_progress(&self, event: IndexingProgressEvent) {
        self.progress.lock().unwrap().push(event);
    }
    fn emit_files_changed(&self, event: FilesChangedEvent) {
        self.files_changed.lock().unwrap().push(event);
    }
    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.notifications.lock().unwrap().push(event);
    }
}

#[test]
fn watcher_debounces_atomic_replacement_and_rescans_on_overflow() {
    let ws = temp_workspace("xms_lib_watch");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    let target = root.join("doc.xmind");
    write_xmind_file(&target, &[("s1", "Main", FixtureTopic::simple("r1", "V1"))]);

    let storage = Storage::open(&ws.join("watch.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let sink = Arc::new(RecordingSink::default());
    let watcher = LibraryWatcher::start(
        storage.clone(),
        WatcherConfig {
            debounce_ms: 150,
            max_dirty_paths: 4,
            scanner: ScannerConfig {
                sharing_retry_delays_ms: [10, 20, 30],
            },
        },
        sink.clone(),
    )
    .unwrap();

    watcher.watch_and_scan_directory(dir.id).unwrap();

    // Atomic temp-file write + rename over target.xmind
    let tmp = root.join("doc.xmind.tmp");
    std::fs::write(
        &tmp,
        build_xmind_json_bytes(&[("s1", "Main", FixtureTopic::simple("r1", "V2"))]),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::rename(&tmp, &target).unwrap();

    // Wait past debounce window and verify V2 was indexed cleanly
    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let rec = storage
            .read(|conn| get_file_by_key(conn, dir.id, "doc.xmind"))
            .unwrap()
            .unwrap();
        let topics = storage
            .read(|conn| list_topics_by_file(conn, rec.id))
            .unwrap();
        if topics.first().is_some_and(|t| t.title == "V2") {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for watcher to index atomic replacement"
        );
        std::thread::sleep(Duration::from_millis(40));
    }

    // Event storm (> max_dirty_paths = 4) triggers full directory rescan
    let rescans_before = watcher.rescan_count();
    for i in 0..8 {
        let fake_path = root.join(format!("storm_{i}.xmind"));
        watcher.inject_event_for_test(Ok(Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![fake_path],
            attrs: Default::default(),
        }));
    }
    // Also inject a rename event for good measure
    watcher.inject_event_for_test(Ok(Event {
        kind: EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
        paths: vec![root.join("storm_a.xmind"), root.join("storm_b.xmind")],
        attrs: Default::default(),
    }));

    let storm_deadline = std::time::Instant::now() + Duration::from_secs(3);
    while watcher.rescan_count() <= rescans_before {
        assert!(
            std::time::Instant::now() < storm_deadline,
            "timed out waiting for storm-triggered directory rescan"
        );
        std::thread::sleep(Duration::from_millis(30));
    }

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn watcher_offline_and_failed_rescan_always_emit_idle_and_notification() {
    let ws = temp_workspace("xms_lib_watch_offline");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();
    write_xmind_file(
        &root.join("one.xmind"),
        &[("s1", "Main", FixtureTopic::simple("r1", "Ok"))],
    );

    let storage = Storage::open(&ws.join("watch_offline.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let sink = Arc::new(RecordingSink::default());
    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            sink.clone(),
        )
        .unwrap(),
    );

    watcher.watch_and_scan_directory(dir.id).unwrap();
    sink.progress.lock().unwrap().clear();
    sink.notifications.lock().unwrap().clear();

    // Remove directory on disk so it becomes unreachable/offline, then trigger async rescan.
    std::fs::remove_dir_all(&root).unwrap();
    rescan_directory_impl(&storage, Some(&watcher), dir.id).unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let saw_idle = sink
            .progress
            .lock()
            .unwrap()
            .iter()
            .any(|e| e.state == IndexingState::Idle);
        let saw_offline_notice = sink
            .notifications
            .lock()
            .unwrap()
            .iter()
            .any(|n| n.code == "OFFLINE");
        if saw_idle && saw_offline_notice {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "offline rescan did not emit terminal Idle and OFFLINE notification; progress={:?}, notices={:?}",
            sink.progress.lock().unwrap(),
            sink.notifications.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let status = watcher.indexing_status().unwrap();
    assert_eq!(status.state, IndexingState::Idle);
    assert_eq!(status.last_error.as_deref(), Some("OFFLINE"));
    assert_eq!(
        storage
            .read(|conn| get_directory(conn, dir.id))
            .unwrap()
            .unwrap()
            .state,
        DirectoryState::Offline
    );

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn watcher_partial_file_failure_preserves_last_error_and_emits_notification() {
    let ws = temp_workspace("xms_lib_watch_partial_fail");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();
    write_xmind_file(
        &root.join("ok.xmind"),
        &[("s1", "Main", FixtureTopic::simple("r1", "Ok"))],
    );
    let corrupt_path = root.join("broken.xmind");
    std::fs::write(&corrupt_path, b"not-a-valid-xmind-zip").unwrap();

    let storage = Storage::open(&ws.join("partial_fail.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let sink = Arc::new(RecordingSink::default());
    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            sink.clone(),
        )
        .unwrap(),
    );

    watcher.watch_and_scan_directory(dir.id).unwrap();

    let status = watcher.indexing_status().unwrap();
    assert_eq!(status.state, IndexingState::Idle);
    assert_eq!(status.failed_files, 1);
    assert_eq!(status.last_error.as_deref(), Some("UNSUPPORTED_FORMAT"));
    assert!(
        sink.notifications
            .lock()
            .unwrap()
            .iter()
            .any(|n| n.code == "UNSUPPORTED_FORMAT"),
        "expected UNSUPPORTED_FORMAT notification, got {:?}",
        sink.notifications.lock().unwrap()
    );

    // Fix the corrupt file and retry rescan -> error clears cleanly.
    std::thread::sleep(Duration::from_millis(25));
    write_xmind_file(
        &corrupt_path,
        &[("s1", "Main", FixtureTopic::simple("r2", "Fixed"))],
    );
    rescan_directory_impl(&storage, Some(&watcher), dir.id).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let st = watcher.indexing_status().unwrap();
        if st.failed_files == 0 && st.last_error.is_none() && st.state == IndexingState::Idle {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "retry rescan did not clear file failure: {st:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

struct FailingWatchBackend;

impl DirWatcherBackend for FailingWatchBackend {
    fn watch(
        &mut self,
        _path: &std::path::Path,
        _mode: notify::RecursiveMode,
    ) -> notify::Result<()> {
        Err(notify::Error::generic(
            "simulated watch registration failure",
        ))
    }

    fn unwatch(&mut self, _path: &std::path::Path) -> notify::Result<()> {
        Ok(())
    }
}

#[test]
fn watcher_watch_registration_failure_preserves_error_and_emits_notification() {
    let ws = temp_workspace("xms_lib_watch_reg_fail");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();
    write_xmind_file(
        &root.join("ok.xmind"),
        &[("s1", "Main", FixtureTopic::simple("r1", "Ok"))],
    );

    let storage = Storage::open(&ws.join("watch_reg_fail.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();

    let sink = Arc::new(RecordingSink::default());
    let watcher = LibraryWatcher::start_with_backend(
        storage,
        WatcherConfig {
            debounce_ms: 80,
            max_dirty_paths: 16,
            scanner: ScannerConfig {
                sharing_retry_delays_ms: [10, 20, 30],
            },
        },
        sink.clone(),
        Box::new(FailingWatchBackend),
    )
    .unwrap();

    watcher.watch_and_scan_directory(dir.id).unwrap();

    let status = watcher.indexing_status().unwrap();
    assert_eq!(status.state, IndexingState::Idle);
    assert_eq!(status.last_error.as_deref(), Some("IO_ERROR"));
    assert!(
        sink.notifications
            .lock()
            .unwrap()
            .iter()
            .any(|n| n.code == "IO_ERROR"),
        "expected IO_ERROR notification on watch registration failure"
    );

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

fn failing_watcher_with_two_dirs(
    name: &str,
) -> (
    std::path::PathBuf,
    Storage,
    Arc<LibraryWatcher>,
    Arc<RecordingSink>,
    i64,
    i64,
) {
    let ws = temp_workspace(name);
    let storage = Storage::open(&ws.join("errs.db")).unwrap();
    let mut ids = Vec::new();
    for sub in ["maps_a", "maps_b"] {
        let root = ws.join(sub);
        std::fs::create_dir_all(&root).unwrap();
        write_xmind_file(
            &root.join("ok.xmind"),
            &[("s1", "Main", FixtureTopic::simple("r1", "Ok"))],
        );
        let dir = storage
            .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
            .unwrap();
        ids.push(dir.id);
    }
    let sink = Arc::new(RecordingSink::default());
    let watcher = Arc::new(
        LibraryWatcher::start_with_backend(
            storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            sink.clone(),
            Box::new(FailingWatchBackend),
        )
        .unwrap(),
    );
    (ws, storage, watcher, sink, ids[0], ids[1])
}

#[test]
fn disabling_or_removing_error_directories_recomputes_and_clears_last_error() {
    let (ws, storage, watcher, sink, a, b) =
        failing_watcher_with_two_dirs("xms_lib_watch_err_clear");
    watcher.watch_and_scan_directory(a).unwrap();
    watcher.watch_and_scan_directory(b).unwrap();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("IO_ERROR")
    );

    // Disabling one failing directory keeps the error: directory B is still a valid error source.
    let events_before = sink.progress.lock().unwrap().len();
    toggle_directory_impl(&storage, Some(&watcher), a, false).unwrap();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("IO_ERROR")
    );

    // Removing the last failing directory leaves no error source -> banner state is cleared and
    // subscribers are notified with a fresh status event.
    remove_directory_impl(&storage, Some(&watcher), b).unwrap();
    assert_eq!(watcher.indexing_status().unwrap().last_error, None);
    assert!(
        sink.progress.lock().unwrap().len() > events_before,
        "expected a refreshed indexing-progress event after error source removal"
    );

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn start_all_with_no_enabled_directory_clears_stale_last_error() {
    let (ws, storage, watcher, _sink, a, b) =
        failing_watcher_with_two_dirs("xms_lib_watch_err_none_enabled");
    watcher.watch_and_scan_directory(a).unwrap();
    watcher.watch_and_scan_directory(b).unwrap();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("IO_ERROR")
    );

    // Directories become disabled without going through unwatch (e.g. settings changed elsewhere).
    storage
        .write(|conn| {
            conn.execute("UPDATE directories SET enabled = 0", [])?;
            Ok(())
        })
        .unwrap();
    watcher.start_all_with_reporting();
    let st = watcher.indexing_status().unwrap();
    assert_eq!(st.state, IndexingState::Idle);
    assert_eq!(st.last_error, None);

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn notify_error_kind_never_contains_local_paths() {
    let secret = std::path::PathBuf::from("C:\\Users\\alice\\SecretMaps");
    let err = notify::Error::path_not_found().add_path(secret.clone());
    assert!(
        err.to_string().contains("SecretMaps"),
        "premise: notify's Display embeds the watched path"
    );
    let kind = notify_error_kind(&err);
    assert_eq!(kind, "path_not_found");
    assert!(!kind.contains("SecretMaps") && !kind.contains("alice"));

    let io = notify::Error::io(std::io::Error::other("boom")).add_path(secret);
    assert_eq!(notify_error_kind(&io), "io");
}

#[test]
fn clean_scan_of_dir_b_preserves_dir_a_scan_error_until_dir_a_removed() {
    let ws = temp_workspace("xms_lib_watch_multi_dir_clean_preserves_err");
    let root_a = ws.join("maps_a");
    let root_b = ws.join("maps_b");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();

    // Directory A has a corrupt file so its scan fails; Directory B is completely valid.
    std::fs::write(root_a.join("broken.xmind"), b"not-a-valid-xmind-zip").unwrap();
    write_xmind_file(
        &root_b.join("ok.xmind"),
        &[("s1", "Main", FixtureTopic::simple("r1", "Ok"))],
    );

    let storage = Storage::open(&ws.join("multi_dir_err.db")).unwrap();
    let dir_a = storage
        .write(|conn| Ok(add_directory_checked(conn, root_a.to_str().unwrap(), None)?.0))
        .unwrap();
    let dir_b = storage
        .write(|conn| Ok(add_directory_checked(conn, root_b.to_str().unwrap(), None)?.0))
        .unwrap();

    let sink = Arc::new(RecordingSink::default());
    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            sink,
        )
        .unwrap(),
    );

    // Multi-dir startup scans A (fails) then B (clean) — B must not clobber A's error.
    watcher.start_all_with_reporting();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("UNSUPPORTED_FORMAT")
    );

    // A subsequent clean scan of B also preserves A's error.
    watcher.watch_and_scan_directory(dir_b.id).unwrap();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("UNSUPPORTED_FORMAT")
    );

    // Disabling directory A clears last_error automatically.
    toggle_directory_impl(&storage, Some(&watcher), dir_a.id, false).unwrap();
    assert_eq!(watcher.indexing_status().unwrap().last_error, None);

    // Re-enabling directory A restores the error, and removing it clears last_error again.
    storage
        .write(|conn| set_directory_enabled(conn, dir_a.id, true))
        .unwrap();
    watcher.watch_and_scan_directory(dir_a.id).unwrap();
    watcher.watch_and_scan_directory(dir_b.id).unwrap();
    assert_eq!(
        watcher.indexing_status().unwrap().last_error.as_deref(),
        Some("UNSUPPORTED_FORMAT")
    );

    remove_directory_impl(&storage, Some(&watcher), dir_a.id).unwrap();
    assert_eq!(watcher.indexing_status().unwrap().last_error, None);

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}
