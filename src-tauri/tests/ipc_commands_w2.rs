mod fixtures;

use std::sync::{Arc, Mutex};

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::library::{
    add_exclusion_impl, list_directories_impl, list_directory_capsules_impl, list_exclusions_impl,
    remove_directory_impl, remove_exclusion_impl, toggle_directory_impl,
};
use xmapseek_lib::commands::search::search_impl;
use xmapseek_lib::commands::tree::{get_local_tree_impl, get_outline_impl};
use xmapseek_lib::dto::{
    AppNotificationEvent, ExclusionKind, FilesChangedEvent, IndexingProgressEvent, IndexingState,
    SearchMode, SearchRequest,
};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::ScannerConfig;
use xmapseek_lib::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::storage::Storage;

#[derive(Default)]
struct CaptureSink {
    progress: Mutex<Vec<IndexingProgressEvent>>,
    files_changed: Mutex<Vec<FilesChangedEvent>>,
}

impl EventSink for CaptureSink {
    fn emit_indexing_progress(&self, event: IndexingProgressEvent) {
        self.progress.lock().unwrap().push(event);
    }
    fn emit_files_changed(&self, event: FilesChangedEvent) {
        self.files_changed.lock().unwrap().push(event);
    }
    fn emit_app_notification(&self, _event: AppNotificationEvent) {}
}

#[test]
fn w2_commands_wire_library_search_tree_and_events() {
    let ws = temp_workspace("xms_cmd_w2");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    write_xmind_file(
        &root.join("alpha/map.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "思维导图",
                "备注信息",
                vec!["v1"],
                vec![FixtureTopic::simple("child", "子节点")],
            ),
        )],
    );

    let storage = Storage::open(&ws.join("cmd.db")).unwrap();
    let sink = Arc::new(CaptureSink::default());
    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig {
                debounce_ms: 100,
                max_dirty_paths: 100,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            sink.clone(),
        )
        .unwrap(),
    );
    let cancel = SearchCancellation::new();

    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), Some("Main"))?.0))
        .unwrap();
    watcher.watch_and_scan_directory(dir.id).unwrap();

    // Events emitted during scan
    assert!(!sink.progress.lock().unwrap().is_empty());
    assert!(!sink.files_changed.lock().unwrap().is_empty());

    let dirs = list_directories_impl(&storage).unwrap();
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].file_count, 1);

    let status = watcher.indexing_status().unwrap();
    assert_eq!(status.state, IndexingState::Idle);
    assert_eq!(status.failed_files, 0);

    let capsules = list_directory_capsules_impl(&storage, Some(dir.id)).unwrap();
    assert_eq!(capsules.len(), 1);
    assert_eq!(capsules[0].subdir, "alpha");

    let resp = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "swdt".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: Some("q1".into()),
        },
    )
    .unwrap();
    assert_eq!(resp.total, 1);
    let file_id = resp.hits[0].file_id;

    let tree = get_local_tree_impl(&storage, file_id, "root", None).unwrap();
    assert_eq!(tree.children.len(), 1);
    let outline = get_outline_impl(&storage, file_id).unwrap();
    assert_eq!(outline.nodes.len(), 2);

    // Exclude "alpha" -> emits files-changed, search/tree/outline hide it
    let ex = add_exclusion_impl(
        &storage,
        Some(sink.as_ref()),
        dir.id,
        ExclusionKind::Dir,
        "alpha".into(),
    )
    .unwrap();
    assert_eq!(
        list_exclusions_impl(&storage, Some(dir.id)).unwrap().len(),
        1
    );
    assert_eq!(
        get_local_tree_impl(&storage, file_id, "root", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    // Remove exclusion -> restored
    remove_exclusion_impl(&storage, Some(sink.as_ref()), ex.id).unwrap();
    assert!(get_outline_impl(&storage, file_id).is_ok());

    // Toggle disabled -> tree returns NOT_FOUND
    toggle_directory_impl(&storage, Some(&watcher), dir.id, false).unwrap();
    assert_eq!(
        get_outline_impl(&storage, file_id).unwrap_err().code,
        ErrorCode::NotFound
    );

    // Remove directory
    remove_directory_impl(&storage, Some(&watcher), dir.id).unwrap();
    assert!(list_directories_impl(&storage).unwrap().is_empty());

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}
