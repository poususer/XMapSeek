mod fixtures;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fixtures::{build_xmind_json_bytes, temp_workspace, write_xmind_file, FixtureTopic};
use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{Event, EventKind};
use xmapseek_lib::dto::{AppNotificationEvent, FilesChangedEvent, IndexingProgressEvent};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::ScannerConfig;
use xmapseek_lib::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use xmapseek_lib::storage::files::get_file_by_key;
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

#[derive(Default)]
struct RecordingSink {
    files_changed: Mutex<Vec<FilesChangedEvent>>,
}

impl EventSink for RecordingSink {
    fn emit_indexing_progress(&self, _event: IndexingProgressEvent) {}
    fn emit_files_changed(&self, event: FilesChangedEvent) {
        self.files_changed.lock().unwrap().push(event);
    }
    fn emit_app_notification(&self, _event: AppNotificationEvent) {}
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
