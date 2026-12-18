mod fixtures;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::library::{
    add_directory_impl, add_exclusion_impl, list_directories_impl, list_directory_capsules_impl,
    list_exclusions_impl, remove_directory_impl, remove_exclusion_impl, rescan_directory_impl,
    toggle_directory_impl,
};
use xmapseek_lib::commands::search::search_with_semantic_impl;
use xmapseek_lib::commands::semantic::{
    cancel_model_download_impl, clear_api_key_impl, configure_semantic_impl,
    get_semantic_status_impl, set_api_key_impl, test_semantic_connection_impl,
};
use xmapseek_lib::commands::system::{get_app_info_impl, get_settings_impl, update_settings_impl};
use xmapseek_lib::commands::tree::{
    copy_branch_markdown_impl, get_local_tree_impl, get_outline_impl, open_file_and_locate_impl,
};
use xmapseek_lib::desktop::clipboard::MemoryClipboard;
use xmapseek_lib::desktop::keystore::MemoryKeystore;
use xmapseek_lib::desktop::locate::{
    ClipboardBackup, ClipboardProbe, LocateConfig, LocateCoordinator, LocatePlatform,
    MemoryFileOpener, WindowSnapshot,
};
use xmapseek_lib::dto::{
    ExclusionKind, LocateOutcome, ModelTier, SearchMode, SearchRequest, SemanticConfig,
    SemanticProvider, Settings, IPC_COMMAND_NAMES, IPC_VERSION,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::watcher::{LibraryWatcher, NoopEventSink, WatcherConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::semantic::download::DownloadConfig;
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::semantic::manifest::ModelManifest;
use xmapseek_lib::semantic::worker::WorkerConfig;
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{HotkeyCoordinator, MemoryHotkeyBackend};

struct DummyLocatePlat;
impl LocatePlatform for DummyLocatePlat {
    fn is_windows(&self) -> bool {
        false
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
    fn write_clipboard_text(&self, _: &str) -> Result<u32, AppError> {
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
    fn sleep(&self, _: Duration) {}
}

#[test]
fn gate_g8_all_26_ipc_commands_registered_and_consistent() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let lib_src = std::fs::read_to_string(manifest_dir.join("src/lib.rs")).unwrap();
    for cmd in IPC_COMMAND_NAMES {
        assert!(
            lib_src.contains(cmd),
            "command '{cmd}' missing from lib.rs generate_handler!"
        );
    }

    let ws = temp_workspace("xms_g8");
    let maps = ws.join("maps");

    write_xmind_file(
        &maps.join("alpha/first.xmind"),
        &[
            (
                "s1",
                "Sheet One",
                FixtureTopic::with_children(
                    "r1",
                    "G8SearchRoot",
                    "G8SearchNote",
                    vec!["tagA"],
                    vec![
                        FixtureTopic::with_children(
                            "c1",
                            "G8SearchChild1",
                            "",
                            vec![],
                            vec![FixtureTopic::simple("gc1", "G8SearchLeaf")],
                        ),
                        FixtureTopic::simple("c2", "G8SearchChild2"),
                    ],
                ),
            ),
            (
                "s2",
                "Sheet Two",
                FixtureTopic::simple("r2", "G8SearchSheetTwo"),
            ),
        ],
    );
    write_xmind_file(
        &maps.join("beta/second.xmind"),
        &[(
            "sb1",
            "Second Sheet",
            FixtureTopic::with_children(
                "rb1",
                "G8SearchBetaRoot",
                "",
                vec![],
                vec![FixtureTopic::simple("cb1", "G8SearchBetaChild")],
            ),
        )],
    );

    let storage = Storage::open(&ws.join("g8.db")).unwrap();
    let watcher = Arc::new(
        LibraryWatcher::start(
            storage.clone(),
            WatcherConfig::default(),
            Arc::new(NoopEventSink),
        )
        .unwrap(),
    );
    let semantic = Arc::new(
        SemanticManager::with_dependencies(
            storage.clone(),
            ws.join("models"),
            ModelManifest::load_embedded().unwrap(),
            Arc::new(MemoryKeystore::new()),
            Arc::new(NoopManagerSink),
            WorkerConfig {
                idle_poll_interval: Duration::from_secs(30),
                ..Default::default()
            },
            DownloadConfig::default(),
        )
        .unwrap(),
    );
    let hotkey = Arc::new(HotkeyCoordinator::new(Arc::new(MemoryHotkeyBackend::new())));
    hotkey.init_startup("Alt+Space", None).unwrap();
    let cancel = SearchCancellation::new();

    // 1. Handshake & version mismatch rule
    let info = get_app_info_impl();
    assert_eq!(info.ipc_version, IPC_VERSION);
    let mismatched_client_major = "2";
    let server_major = info.ipc_version.split('.').next().unwrap();
    assert_ne!(mismatched_client_major, server_major);
    // Storage higher user_version -> VERSION_MISMATCH
    let newer_db = ws.join("newer.db");
    let newer_s = Storage::open(&newer_db).unwrap();
    newer_s
        .write(|conn| {
            conn.execute_batch("PRAGMA user_version = 999;")?;
            Ok(())
        })
        .unwrap();
    drop(newer_s);
    assert_eq!(
        Storage::open(&newer_db).err().unwrap().code,
        ErrorCode::VersionMismatch
    );

    // 2. Concurrent idempotent config writes (settings, directory, exclusion)
    let dir = add_directory_impl(
        &storage,
        None,
        maps.to_str().unwrap().into(),
        Some("Maps".into()),
    )
    .unwrap();
    watcher.watch_and_scan_directory(dir.id).unwrap();

    let s_target = Settings {
        shortcut: "Ctrl+Alt+K".into(),
        locate_enabled: true,
    };
    let h1 = {
        let st = storage.clone();
        let hk = Arc::clone(&hotkey);
        let req = s_target.clone();
        std::thread::spawn(move || update_settings_impl(&st, &hk, req).unwrap())
    };
    let h2 = {
        let st = storage.clone();
        let hk = Arc::clone(&hotkey);
        let req = s_target.clone();
        std::thread::spawn(move || update_settings_impl(&st, &hk, req).unwrap())
    };
    assert_eq!(h1.join().unwrap(), s_target);
    assert_eq!(h2.join().unwrap(), s_target);
    assert_eq!(get_settings_impl(&storage).unwrap(), s_target);

    let d_dup1 = add_directory_impl(&storage, None, maps.to_str().unwrap().into(), None).unwrap();
    let d_dup2 = add_directory_impl(&storage, None, maps.to_str().unwrap().into(), None).unwrap();
    assert_eq!(d_dup1.id, dir.id);
    assert_eq!(d_dup2.id, dir.id);
    assert_eq!(list_directories_impl(&storage).unwrap().len(), 1);
    assert!(
        list_directory_capsules_impl(&storage, Some(dir.id))
            .unwrap()
            .len()
            >= 2
    );
    rescan_directory_impl(&storage, Some(&watcher), dir.id).unwrap();

    // 3. Paginated search + flat hits == grouped hits consistency
    let page1 = search_with_semantic_impl(
        &storage,
        &cancel,
        &semantic,
        SearchRequest {
            query: "G8Search".into(),
            mode: SearchMode::Hybrid,
            limit: Some(3),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: Some("p1".into()),
        },
    )
    .unwrap();
    let page2 = search_with_semantic_impl(
        &storage,
        &cancel,
        &semantic,
        SearchRequest {
            query: "G8Search".into(),
            mode: SearchMode::Hybrid,
            limit: Some(3),
            offset: Some(3),
            path_filters: None,
            file_id: None,
            request_id: Some("p2".into()),
        },
    )
    .unwrap();
    let full = search_with_semantic_impl(
        &storage,
        &cancel,
        &semantic,
        SearchRequest {
            query: "G8Search".into(),
            mode: SearchMode::Hybrid,
            limit: Some(50),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: Some("full".into()),
        },
    )
    .unwrap();

    assert_eq!(full.total, 7);
    assert_eq!(page1.hits.len() + page2.hits.len(), 6);
    let mut combined_page_ids: Vec<_> = page1
        .hits
        .iter()
        .chain(page2.hits.iter())
        .map(|h| (h.file_id, h.topic_id.clone()))
        .collect();
    let full_prefix: Vec<_> = full
        .hits
        .iter()
        .take(6)
        .map(|h| (h.file_id, h.topic_id.clone()))
        .collect();
    assert_eq!(combined_page_ids, full_prefix);
    combined_page_ids.clear();

    let flat_set: HashSet<(i64, String)> = full
        .hits
        .iter()
        .map(|h| (h.file_id, h.topic_id.clone()))
        .collect();
    let mut grouped_set: HashSet<(i64, String)> = HashSet::new();
    for g in &full.groups {
        assert_eq!(g.count as usize, g.hits.len());
        let min_rank = g.hits.iter().map(|h| h.rank).min().unwrap();
        assert_eq!(g.best_rank, min_rank);
        for h in &g.hits {
            grouped_set.insert((h.file_id, h.topic_id.clone()));
        }
    }
    assert_eq!(flat_set, grouped_set);

    let first_file_id = full
        .hits
        .iter()
        .find(|h| h.topic_id == "r1")
        .unwrap()
        .file_id;

    // 4. Cross-sheet outline + local tree
    let outline = get_outline_impl(&storage, first_file_id).unwrap();
    assert_eq!(outline.sheets.len(), 2);
    assert_eq!(outline.nodes.len(), 5);
    let tree = get_local_tree_impl(&storage, first_file_id, "c1", None).unwrap();
    assert_eq!(tree.parent.as_ref().unwrap().topic_id, "r1");
    assert_eq!(tree.siblings.len(), 1);
    assert_eq!(tree.children.len(), 1);

    // 5. Verbatim copy_branch_markdown + open_file_and_locate
    let cb = MemoryClipboard::new();
    let copy_res = copy_branch_markdown_impl(&storage, &cb, first_file_id, "c1").unwrap();
    assert_eq!(copy_res.node_count, 2);
    assert_eq!(cb.get_text().unwrap(), "- G8SearchChild1\n  - G8SearchLeaf");

    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();
    let open_res = open_file_and_locate_impl(
        &storage,
        &coord,
        &opener,
        &DummyLocatePlat,
        None,
        first_file_id,
        "c1",
        false,
        &LocateConfig::default(),
    )
    .unwrap();
    assert!(open_res.opened);
    assert_eq!(open_res.locate, LocateOutcome::Skipped);

    // 6. Exclusions, status, semantic commands
    let ex1 =
        add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "beta".into()).unwrap();
    let ex2 =
        add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "beta".into()).unwrap();
    assert_eq!(ex1.id, ex2.id);
    assert_eq!(
        list_exclusions_impl(&storage, Some(dir.id)).unwrap().len(),
        1
    );
    remove_exclusion_impl(&storage, None, ex1.id).unwrap();

    assert!(watcher.indexing_status().is_ok());
    assert!(!get_semantic_status_impl(&semantic).unwrap().ready);
    assert!(configure_semantic_impl(
        &semantic,
        SemanticConfig {
            provider: SemanticProvider::Onnx,
            onnx_tier: Some(ModelTier::Fast),
            base_url: None,
            model: None,
            cloud_consent: None,
        }
    )
    .is_ok());
    set_api_key_impl(&semantic, "sk-g8testsecret123456".into()).unwrap();
    clear_api_key_impl(&semantic).unwrap();
    cancel_model_download_impl(&semantic).unwrap();
    assert!(!test_semantic_connection_impl(&semantic).unwrap().ok);

    toggle_directory_impl(&storage, Some(&watcher), dir.id, false).unwrap();
    remove_directory_impl(&storage, Some(&watcher), dir.id).unwrap();
    assert!(list_directories_impl(&storage).unwrap().is_empty());

    semantic.shutdown();
    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}
