mod fixtures;

use std::sync::Arc;
use std::time::Duration;

use fixtures::{build_xmind_json_bytes, temp_workspace, write_xmind_file, FixtureTopic};
use notify::event::CreateKind;
use notify::{Event, EventKind};
use xmapseek_lib::commands::library::{
    add_exclusion_impl, list_directories_impl, remove_exclusion_impl,
};
use xmapseek_lib::commands::search::search_impl;
use xmapseek_lib::commands::tree::{get_local_tree_impl, get_outline_impl};
use xmapseek_lib::dto::{DirectoryState, ExclusionKind, PathFilter, SearchMode, SearchRequest};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::library::watcher::{LibraryWatcher, NoopEventSink, WatcherConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::storage::files::list_files_by_dir;
use xmapseek_lib::storage::Storage;

#[test]
fn gate_g3_library_multi_dir_offline_storm_and_exclusions() {
    let ws = temp_workspace("xms_g3");
    let dir1_path = ws.join("dir1");
    let dir2_path = ws.join("dir2");
    std::fs::create_dir_all(&dir1_path).unwrap();
    std::fs::create_dir_all(&dir2_path).unwrap();

    // Two directories with same-named subdir "shared", plus "a" and "ab" in dir1
    write_xmind_file(
        &dir1_path.join("shared/doc1.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("d1_s", "SharedOneMarker"),
        )],
    );
    write_xmind_file(
        &dir2_path.join("shared/doc2.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("d2_s", "SharedTwoMarker"),
        )],
    );
    write_xmind_file(
        &dir1_path.join("a/only_a.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("a_root", "OnlyAlphaSecret"),
        )],
    );
    write_xmind_file(
        &dir1_path.join("ab/keep_ab.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("ab_root", "KeepAlphaBeta"),
        )],
    );

    let db_path = ws.join("g3.db");
    let storage = Storage::open(&db_path).unwrap();
    let cfg = ScannerConfig {
        sharing_retry_delays_ms: [10, 20, 30],
    };

    let (d1, d2) = storage
        .write(|conn| {
            let d1 = add_directory_checked(conn, dir1_path.to_str().unwrap(), Some("D1"))?.0;
            let d2 = add_directory_checked(conn, dir2_path.to_str().unwrap(), Some("D2"))?.0;
            Ok((d1, d2))
        })
        .unwrap();

    scan_directory(&storage, d1.id, &cfg, None).unwrap();
    scan_directory(&storage, d2.id, &cfg, None).unwrap();

    let cancel = SearchCancellation::new();

    // 1. Two dirs with same-named subdir "shared" never mix
    let resp_d1 = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "Shared".into(),
            mode: SearchMode::Lexical,
            limit: Some(20),
            offset: Some(0),
            path_filters: Some(vec![PathFilter {
                dir_id: d1.id,
                subdir: Some("shared".into()),
            }]),
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(resp_d1.total, 1);
    assert_eq!(resp_d1.hits[0].dir_id, d1.id);
    assert_eq!(resp_d1.hits[0].title, "SharedOneMarker");

    // 2. Offline edit while app stopped -> startup scan catches missed update
    std::thread::sleep(Duration::from_millis(25));
    write_xmind_file(
        &dir2_path.join("shared/doc2.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("d2_s", "SharedTwoUpdated"),
        )],
    );
    let watcher = LibraryWatcher::start(
        storage.clone(),
        WatcherConfig {
            debounce_ms: 120,
            max_dirty_paths: 4,
            scanner: cfg.clone(),
        },
        Arc::new(NoopEventSink),
    )
    .unwrap();
    watcher.start_all().unwrap();

    let resp_d2 = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "SharedTwoUpdated".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: Some(vec![PathFilter {
                dir_id: d2.id,
                subdir: Some("shared".into()),
            }]),
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(resp_d2.total, 1);

    // 3. Atomic replacement + event storm handled cleanly
    let tmp_path = dir1_path.join("ab/keep_ab.xmind.tmp");
    std::fs::write(
        &tmp_path,
        build_xmind_json_bytes(&[(
            "s1",
            "Main",
            FixtureTopic::simple("ab_root", "KeepAlphaBetaV2"),
        )]),
    )
    .unwrap();
    std::fs::rename(&tmp_path, dir1_path.join("ab/keep_ab.xmind")).unwrap();

    let storm_before = watcher.rescan_count();
    for i in 0..8 {
        watcher.inject_event_for_test(Ok(Event {
            kind: EventKind::Create(CreateKind::File),
            paths: vec![dir1_path.join(format!("storm_{i}.xmind"))],
            attrs: Default::default(),
        }));
    }

    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let r = search_impl(
            &storage,
            &cancel,
            SearchRequest {
                query: "KeepAlphaBetaV2".into(),
                mode: SearchMode::Lexical,
                limit: Some(10),
                offset: Some(0),
                path_filters: None,
                file_id: None,
                request_id: None,
            },
        )
        .unwrap();
        if r.total == 1 && watcher.rescan_count() > storm_before {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for atomic replace + storm rescan"
        );
        std::thread::sleep(Duration::from_millis(40));
    }

    // 4. Exclude "a" -> does NOT hurt "ab"; search/tree/outline hide "a" (NOT_FOUND); remove restores
    let file_a = storage
        .read(|conn| list_files_by_dir(conn, d1.id))
        .unwrap()
        .into_iter()
        .find(|f| f.rel_path == "a/only_a.xmind")
        .unwrap();

    let ex = add_exclusion_impl(&storage, None, d1.id, ExclusionKind::Dir, "a".into()).unwrap();

    // "a" is NOT found in search, while "ab" IS still found
    let search_a = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "OnlyAlphaSecret".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(search_a.total, 0);

    let search_ab = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "KeepAlphaBetaV2".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(search_ab.total, 1);

    assert_eq!(
        get_local_tree_impl(&storage, file_a.id, "a_root", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        get_outline_impl(&storage, file_a.id).unwrap_err().code,
        ErrorCode::NotFound
    );

    // remove_exclusion restores immediately
    remove_exclusion_impl(&storage, None, ex.id).unwrap();
    let search_a_restored = search_impl(
        &storage,
        &cancel,
        SearchRequest {
            query: "OnlyAlphaSecret".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(search_a_restored.total, 1);
    assert!(get_local_tree_impl(&storage, file_a.id, "a_root", None).is_ok());
    assert!(get_outline_impl(&storage, file_a.id).is_ok());

    // 5. Disconnect dir1 -> marked offline, index preserved, tree/outline return NOT_FOUND
    watcher.unwatch_directory(d1.id);
    std::fs::remove_dir_all(&dir1_path).unwrap();
    let rep_off = scan_directory(&storage, d1.id, &cfg, None).unwrap();
    assert!(rep_off.offline);

    let dirs_now = list_directories_impl(&storage).unwrap();
    let d1_now = dirs_now.iter().find(|d| d.id == d1.id).unwrap();
    assert_eq!(d1_now.state, DirectoryState::Offline);
    assert_eq!(d1_now.file_count, 3); // index preserved!

    assert_eq!(
        get_local_tree_impl(&storage, file_a.id, "a_root", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        get_outline_impl(&storage, file_a.id).unwrap_err().code,
        ErrorCode::NotFound
    );

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}
