mod fixtures;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use rusqlite::Connection;
use xmapseek_lib::commands::library::{
    add_directory_impl, add_exclusion_impl, remove_exclusion_impl, rescan_directory_impl,
    toggle_directory_impl,
};
use xmapseek_lib::commands::search::search_with_semantic_impl;
use xmapseek_lib::commands::semantic::configure_semantic_impl;
use xmapseek_lib::commands::system::update_settings_impl;
use xmapseek_lib::commands::tree::get_local_tree_impl;
use xmapseek_lib::desktop::keystore::MemoryKeystore;
use xmapseek_lib::dto::{
    AppNotificationEvent, ExclusionKind, FilesChangedEvent, IndexingProgressEvent, IndexingState,
    ModelTier, NotificationLevel, SearchMode, SearchRequest, SemanticConfig, SemanticProvider,
    Settings,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::library::watcher::{EventSink, LibraryWatcher, WatcherConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::semantic::download::DownloadConfig;
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::semantic::manifest::ModelManifest;
use xmapseek_lib::semantic::openai::{
    restore_ordered_openai_embeddings, OpenAiEmbedItem, OpenAiEmbedResponse,
};
use xmapseek_lib::semantic::worker::WorkerConfig;
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, Purpose};
use xmapseek_lib::storage::directories::list_directories;
use xmapseek_lib::storage::embeddings::count_vector_coverage;
use xmapseek_lib::storage::exclusions::list_exclusions;
use xmapseek_lib::storage::files::list_files_by_dir;
use xmapseek_lib::storage::schema::{configure_connection, migrate, user_version};
use xmapseek_lib::storage::settings::{get_scanning_paused_reason, get_semantic_config};
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{
    backup_stale_marker_path, backup_user_config, open_storage_with_recovery, HotkeyCoordinator,
    MemoryHotkeyBackend, StartupNoticeBuffer,
};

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

struct RateLimitedEmbedder {
    spec: ModelSpec,
}

impl RateLimitedEmbedder {
    fn new() -> Self {
        Self {
            spec: ModelSpec {
                model_id: "openai:rate-limited#s1".into(),
                provider: SemanticProvider::Openai,
                tier: None,
                display_name: "RateLimited".into(),
                dim: 3,
                max_tokens: 128,
                locality: Locality::Cloud,
                schema_version: 1,
            },
        }
    }
}

impl Embedder for RateLimitedEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, _texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        Err(AppError::new(
            ErrorCode::ProviderError,
            "HTTP 429 Too Many Requests",
        ))
    }
}

#[test]
fn gate_g10_migration_interrupt_disk_full_and_db_corruption_recovery() {
    let ws = temp_workspace("xms_g10_db");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("public/visible.xmind"),
        &[("s1", "Main", FixtureTopic::simple("v1", "VisibleNode"))],
    );
    write_xmind_file(
        &maps.join("secret/hidden.xmind"),
        &[("s1", "Main", FixtureTopic::simple("h1", "HiddenSecretNode"))],
    );

    // 1. Interrupted migration rolls back cleanly and recovers
    let mig_db = ws.join("mig_interrupt.db");
    {
        let mut conn = Connection::open(&mig_db).unwrap();
        configure_connection(&conn, false).unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch("CREATE TABLE directories(id INTEGER PRIMARY KEY);")
            .unwrap();
        // dropped uncommitted
        drop(tx);
        assert_eq!(user_version(&conn).unwrap(), 0);
        migrate(&mut conn, Some(&mig_db)).unwrap();
        assert_eq!(user_version(&conn).unwrap(), 1);
    }

    // 2. Disk full errors map accurately to ErrorCode::DiskFull
    let sqlite_full = AppError::from(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
        None,
    ));
    assert_eq!(sqlite_full.code, ErrorCode::DiskFull);
    let io_full = AppError::from(std::io::Error::from_raw_os_error(112));
    assert_eq!(io_full.code, ErrorCode::DiskFull);

    // 3. Seed healthy DB + config backup, then corrupt DB and verify quarantine + restoration
    let db_path = ws.join("main.db");
    let backup_path = ws.join("main.config-backup.json");
    {
        let storage = Storage::open(&db_path).unwrap();
        storage
            .update_settings(&Settings {
                shortcut: "Ctrl+Alt+X".into(),
                locate_enabled: true,
            })
            .unwrap();
        let dir = storage
            .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), Some("Maps"))?.0))
            .unwrap();
        scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
        add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "secret".into()).unwrap();
        backup_user_config(&storage, &backup_path).unwrap();
    }

    // Overwrite DB header with garbage to simulate corruption
    std::fs::write(&db_path, b"CORRUPT_SQLITE_HEADER_BYTES_00000000000000").unwrap();
    let sink = CaptureSink::default();
    let recovered = open_storage_with_recovery(&db_path, &backup_path, Some(&sink)).unwrap();
    assert!(recovered.recovered_from_corruption);
    assert!(!recovered.scanning_paused_for_confirmation);
    assert!(recovered.quarantine_path.as_ref().unwrap().exists());
    assert!(!sink.notifications.lock().unwrap().is_empty());

    // Restored settings, directory, and exclusions (BEFORE rescan!)
    assert_eq!(
        recovered.storage.get_settings().unwrap().shortcut,
        "Ctrl+Alt+X"
    );
    let dirs = recovered.storage.read(list_directories).unwrap();
    assert_eq!(dirs.len(), 1);
    let exs = recovered
        .storage
        .read(|conn| list_exclusions(conn, Some(dirs[0].id)))
        .unwrap();
    assert_eq!(exs.len(), 1);
    assert_eq!(exs[0].rel_path, "secret");

    // Rescan restores visible file while excluded file remains NOT_FOUND
    scan_directory(
        &recovered.storage,
        dirs[0].id,
        &ScannerConfig::default(),
        None,
    )
    .unwrap();
    let files = recovered
        .storage
        .read(|conn| list_files_by_dir(conn, dirs[0].id))
        .unwrap();
    let hidden_file = files
        .iter()
        .find(|f| f.rel_path == "secret/hidden.xmind")
        .unwrap();
    assert!(hidden_file.excluded);
    assert_eq!(
        get_local_tree_impl(&recovered.storage, hidden_file.id, "h1", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    // 4. Corrupt DB + unreadable backup -> pauses scanning & outbound until user confirmation
    let db_path2 = ws.join("no_backup.db");
    let bad_backup = ws.join("bad_backup.json");
    std::fs::write(&db_path2, b"CORRUPT_DB").unwrap();
    std::fs::write(&bad_backup, b"{broken-json").unwrap();
    let paused = open_storage_with_recovery(&db_path2, &bad_backup, Some(&sink)).unwrap();
    assert!(paused.recovered_from_corruption);
    assert!(paused.scanning_paused_for_confirmation);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_dimension_mismatch_rate_limit_and_lexical_fallback() {
    let ws = temp_workspace("xms_g10_sem");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("doc.xmind"),
        &[("s1", "Main", FixtureTopic::simple("t1", "韧性恢复测试"))],
    );

    let storage = Storage::open(&ws.join("sem.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    // 1. Wrong vector dimension is rejected without polluting embeddings
    let wrong_dim_resp = OpenAiEmbedResponse {
        data: vec![OpenAiEmbedItem {
            index: 0,
            embedding: vec![1.0, 0.0], // expected dim 3
        }],
    };
    let wrong_dim = restore_ordered_openai_embeddings(wrong_dim_resp, 1, Some(3));
    assert_eq!(wrong_dim.unwrap_err().code, ErrorCode::ProviderError);
    let (ready, _) = storage
        .read(|conn| count_vector_coverage(conn, Some("m-dim-test")))
        .unwrap();
    assert_eq!(ready, 0);

    // 2. Continuous rate limiting (429) opens worker circuit breaker, yet lexical search still works when semantic is turned off
    let mgr = SemanticManager::with_dependencies(
        storage.clone(),
        ws.join("models"),
        ModelManifest::load_embedded().unwrap(),
        Arc::new(MemoryKeystore::new()),
        Arc::new(NoopManagerSink),
        WorkerConfig {
            batch_size: 8,
            circuit_threshold: 3,
            circuit_cooldown: Duration::from_secs(60),
            idle_poll_interval: Duration::from_millis(20),
            yield_wait: Duration::from_millis(10),
        },
        DownloadConfig::default(),
    )
    .unwrap();

    mgr.activate_custom_embedder_for_test(
        SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some("https://api.example.com/v1".into()),
            model: Some("rate-limited".into()),
            cloud_consent: Some(true),
        },
        Arc::new(RateLimitedEmbedder::new()),
    )
    .unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let snap = mgr.worker().snapshot();
        if snap.consecutive_transient_failures >= 3 && snap.circuit_open_until.is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "circuit breaker did not open under continuous rate limits: {snap:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    // Turn semantic off -> lexical search immediately succeeds
    configure_semantic_impl(
        &mgr,
        SemanticConfig {
            provider: SemanticProvider::Off,
            onnx_tier: None,
            base_url: None,
            model: None,
            cloud_consent: None,
        },
    )
    .unwrap();
    let cancel = SearchCancellation::new();
    let resp = search_with_semantic_impl(
        &storage,
        &cancel,
        &mgr,
        SearchRequest {
            query: "韧性".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(resp.total, 1);

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_db_recovery_paused_scan_persists_exposes_status_and_resumes_on_confirm() {
    let ws = temp_workspace("xms_g10_paused_resume");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("sample.xmind"),
        &[("s1", "Main", FixtureTopic::simple("t1", "RecoveredTopic"))],
    );

    let db_path = ws.join("paused.db");
    let bad_backup = ws.join("bad_backup.json");
    std::fs::write(&db_path, b"CORRUPT_DB_BYTES").unwrap();
    std::fs::write(&bad_backup, b"{invalid-json").unwrap();

    let sink = Arc::new(CaptureSink::default());
    let first = open_storage_with_recovery(&db_path, &bad_backup, Some(sink.as_ref())).unwrap();
    assert!(first.recovered_from_corruption);
    assert!(first.scanning_paused_for_confirmation);
    drop(first.storage);

    // Reopening before user confirmation MUST stay paused (persisted in settings).
    let reopened = open_storage_with_recovery(&db_path, &bad_backup, Some(sink.as_ref())).unwrap();
    assert!(!reopened.recovered_from_corruption);
    assert!(reopened.scanning_paused_for_confirmation);

    // Add a directory while paused, and verify indexing_status exposes paused_reason to frontend.
    let dir = reopened
        .storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    let watcher = Arc::new(
        LibraryWatcher::start(
            reopened.storage.clone(),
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
    let paused_status = watcher.indexing_status().unwrap();
    assert!(paused_status.paused_reason.is_some());
    assert!(reopened
        .storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .is_empty());

    // User confirms & resumes scanning via rescan_directory_impl(0) -> clears pause & scans dirs.
    rescan_directory_impl(&reopened.storage, Some(&watcher), 0).unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let st = watcher.indexing_status().unwrap();
        let files = reopened
            .storage
            .read(|conn| list_files_by_dir(conn, dir.id))
            .unwrap();
        if st.paused_reason.is_none() && st.state == IndexingState::Idle && files.len() == 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "confirm resume did not clear paused_reason and index directory: status={st:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    watcher.shutdown();
    drop(reopened.storage);

    // Subsequent startup is no longer paused.
    let after_confirm = open_storage_with_recovery(&db_path, &bad_backup, None).unwrap();
    assert!(!after_confirm.scanning_paused_for_confirmation);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_paused_gate_blocks_single_dir_ops_and_startup_notices_survive_polls() {
    let ws = temp_workspace("xms_g10_paused_gate");
    let maps = ws.join("maps");
    let extra = ws.join("extra");
    write_xmind_file(
        &maps.join("sample.xmind"),
        &[("s1", "Main", FixtureTopic::simple("t1", "PausedGateTopic"))],
    );
    write_xmind_file(
        &extra.join("extra.xmind"),
        &[("s1", "Main", FixtureTopic::simple("t2", "ExtraTopic"))],
    );

    let db_path = ws.join("paused_gate.db");
    let bad_backup = ws.join("bad_backup.json");
    std::fs::write(&db_path, b"CORRUPT_DB_BYTES").unwrap();
    std::fs::write(&bad_backup, b"{invalid-json").unwrap();

    let sink = Arc::new(CaptureSink::default());
    let recovered = open_storage_with_recovery(&db_path, &bad_backup, Some(sink.as_ref())).unwrap();
    assert!(recovered.scanning_paused_for_confirmation);

    // Feed startup notifications (DB pause + hotkey conflict) into StartupNoticeBuffer.
    let buffer = StartupNoticeBuffer::new();
    for ev in sink.notifications.lock().unwrap().iter() {
        buffer.record(ev);
    }
    buffer.record(&AppNotificationEvent {
        level: NotificationLevel::Warn,
        code: "HOTKEY_CONFLICT".to_string(),
        message: "Global shortcut conflict".to_string(),
    });
    buffer.mark_startup_scan_finished();

    // Repeated polls MUST NOT drop or clear startup notices before user confirmation.
    let poll1 = buffer.snapshot(Some("dbRecoveryExclusionsUnverified"));
    let poll2 = buffer.snapshot(Some("dbRecoveryExclusionsUnverified"));
    let poll3 = buffer.snapshot(Some("dbRecoveryExclusionsUnverified"));
    assert_eq!(poll1.len(), 2);
    assert_eq!(poll1, poll2);
    assert_eq!(poll2, poll3);
    assert!(poll1.iter().any(|n| n.code == "SCANNING_PAUSED"));
    assert!(poll1.iter().any(|n| n.code == "HOTKEY_CONFLICT"));

    // Seed a directory row directly in DB (as recovery from partial backup does).
    let dir = recovered
        .storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    let watcher = Arc::new(
        LibraryWatcher::start(
            recovered.storage.clone(),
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

    // While paused, add_directory / toggle_directory(true) / rescan_directory(dir_id) MUST fail with Busy and NOT clear pause.
    assert_eq!(
        add_directory_impl(
            &recovered.storage,
            Some(&watcher),
            extra.to_str().unwrap().to_string(),
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::Busy
    );
    assert_eq!(
        toggle_directory_impl(&recovered.storage, Some(&watcher), dir.id, true)
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );
    assert_eq!(
        rescan_directory_impl(&recovered.storage, Some(&watcher), dir.id)
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );

    // Pause flag remains set and no files were indexed.
    assert!(recovered
        .storage
        .read(get_scanning_paused_reason)
        .unwrap()
        .is_some());
    assert!(recovered
        .storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap()
        .is_empty());

    // Disabling a directory while paused IS permitted for safety, then global confirm clears pause.
    toggle_directory_impl(&recovered.storage, Some(&watcher), dir.id, false).unwrap();
    assert!(recovered
        .storage
        .read(get_scanning_paused_reason)
        .unwrap()
        .is_some());

    // Global confirmation clears pause flag, filters SCANNING_PAUSED out of startup notices, and allows normal ops.
    rescan_directory_impl(&recovered.storage, Some(&watcher), 0).unwrap();
    assert!(recovered
        .storage
        .read(get_scanning_paused_reason)
        .unwrap()
        .is_none());
    let after_confirm_notices = buffer.snapshot(None);
    assert!(!after_confirm_notices
        .iter()
        .any(|n| n.code == "SCANNING_PAUSED"));
    assert!(after_confirm_notices
        .iter()
        .any(|n| n.code == "HOTKEY_CONFLICT"));

    toggle_directory_impl(&recovered.storage, Some(&watcher), dir.id, true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let files = recovered
            .storage
            .read(|conn| list_files_by_dir(conn, dir.id))
            .unwrap();
        if files.len() == 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "directory was not scanned after global confirm resume"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_command_mutations_sync_backup_and_preserve_exclusions_on_recovery() {
    let ws = temp_workspace("xms_g10_cmd_backup_sync");
    let maps_a = ws.join("maps_a");
    let maps_b = ws.join("maps_b");
    write_xmind_file(
        &maps_a.join("public/visible.xmind"),
        &[("s1", "Main", FixtureTopic::simple("v1", "VisibleTopic"))],
    );
    write_xmind_file(
        &maps_a.join("secret/hidden.xmind"),
        &[("s1", "Main", FixtureTopic::simple("h1", "PrivateTopic"))],
    );
    write_xmind_file(
        &maps_a.join("temp_ex/temp.xmind"),
        &[("s1", "Main", FixtureTopic::simple("t1", "TempTopic"))],
    );
    write_xmind_file(
        &maps_b.join("b.xmind"),
        &[("s1", "Main", FixtureTopic::simple("b1", "DisabledDirTopic"))],
    );

    let db_path = ws.join("cmd_sync.db");
    let backup_path = ws.join("cmd_sync.config-backup.json");
    let sink = Arc::new(CaptureSink::default());

    {
        let opened =
            open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
        assert!(!opened.recovered_from_corruption);
        let storage = opened.storage;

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
                Arc::clone(&sink) as Arc<dyn EventSink>,
            )
            .unwrap(),
        );

        let hk = HotkeyCoordinator::new(Arc::new(MemoryHotkeyBackend::new()));
        hk.init_startup("Alt+Space", None).unwrap();
        update_settings_impl(
            &storage,
            &hk,
            Settings {
                shortcut: "Ctrl+Alt+K".into(),
                locate_enabled: true,
            },
        )
        .unwrap();

        let mgr = SemanticManager::with_dependencies(
            storage.clone(),
            ws.join("models"),
            ModelManifest::load_embedded().unwrap(),
            Arc::new(MemoryKeystore::new()),
            Arc::new(NoopManagerSink),
            WorkerConfig::default(),
            DownloadConfig::default(),
        )
        .unwrap();
        configure_semantic_impl(
            &mgr,
            SemanticConfig {
                provider: SemanticProvider::Onnx,
                onnx_tier: Some(ModelTier::Precise),
                base_url: None,
                model: None,
                cloud_consent: None,
            },
        )
        .unwrap();

        let dir_a = add_directory_impl(
            &storage,
            Some(&watcher),
            maps_a.to_str().unwrap().to_string(),
            Some("Alpha".into()),
        )
        .unwrap();
        let dir_b = add_directory_impl(
            &storage,
            Some(&watcher),
            maps_b.to_str().unwrap().to_string(),
            Some("Beta".into()),
        )
        .unwrap();
        toggle_directory_impl(&storage, Some(&watcher), dir_b.id, false).unwrap();

        add_exclusion_impl(
            &storage,
            Some(sink.as_ref()),
            dir_a.id,
            ExclusionKind::Dir,
            "secret".into(),
        )
        .unwrap();
        let temp_ex = add_exclusion_impl(
            &storage,
            Some(sink.as_ref()),
            dir_a.id,
            ExclusionKind::Dir,
            "temp_ex".into(),
        )
        .unwrap();
        remove_exclusion_impl(&storage, Some(sink.as_ref()), temp_ex.id).unwrap();

        assert!(
            backup_path.exists(),
            "backup file must be created automatically by real command paths"
        );
        assert!(!backup_stale_marker_path(&backup_path).exists());

        mgr.shutdown();
        watcher.shutdown();
    }

    // Corrupt DB and verify startup recovery restores every command mutation faithfully without regression.
    std::fs::write(&db_path, b"CORRUPT_DB_AFTER_REAL_COMMANDS").unwrap();
    let recovered =
        open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
    assert!(recovered.recovered_from_corruption);
    assert!(!recovered.scanning_paused_for_confirmation);

    let settings = recovered.storage.get_settings().unwrap();
    assert_eq!(settings.shortcut, "Ctrl+Alt+K");
    assert!(settings.locate_enabled);

    let sem_cfg = recovered
        .storage
        .read(get_semantic_config)
        .unwrap()
        .expect("semantic config must be restored");
    assert_eq!(sem_cfg.provider, SemanticProvider::Onnx);
    assert_eq!(sem_cfg.onnx_tier, Some(ModelTier::Precise));

    let dirs = recovered.storage.read(list_directories).unwrap();
    assert_eq!(dirs.len(), 2);
    let dir_a = dirs
        .iter()
        .find(|d| d.alias.as_deref() == Some("Alpha"))
        .unwrap();
    let dir_b = dirs
        .iter()
        .find(|d| d.alias.as_deref() == Some("Beta"))
        .unwrap();
    assert!(dir_a.enabled);
    assert!(!dir_b.enabled);

    let exs = recovered
        .storage
        .read(|conn| list_exclusions(conn, Some(dir_a.id)))
        .unwrap();
    assert_eq!(exs.len(), 1);
    assert_eq!(exs[0].rel_path, "secret");

    scan_directory(
        &recovered.storage,
        dir_a.id,
        &ScannerConfig::default(),
        None,
    )
    .unwrap();
    let files = recovered
        .storage
        .read(|conn| list_files_by_dir(conn, dir_a.id))
        .unwrap();
    let hidden = files
        .iter()
        .find(|f| f.rel_path == "secret/hidden.xmind")
        .unwrap();
    let visible = files
        .iter()
        .find(|f| f.rel_path == "public/visible.xmind")
        .unwrap();
    assert!(hidden.excluded);
    assert!(!visible.excluded);
    assert_eq!(
        get_local_tree_impl(&recovered.storage, hidden.id, "h1", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert!(get_local_tree_impl(&recovered.storage, visible.id, "v1", None).is_ok());

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_backup_write_failure_marks_stale_and_blocks_silent_recovery() {
    let ws = temp_workspace("xms_g10_stale_backup_gate");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("public/visible.xmind"),
        &[("s1", "Main", FixtureTopic::simple("v1", "VisibleTopic"))],
    );
    write_xmind_file(
        &maps.join("secret/hidden.xmind"),
        &[("s1", "Main", FixtureTopic::simple("h1", "PrivateTopic"))],
    );

    let db_path = ws.join("stale.db");
    let backup_path = ws.join("stale.config-backup.json");
    let sink = Arc::new(CaptureSink::default());

    let dir_id = {
        let opened =
            open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
        let storage = opened.storage;

        let dir =
            add_directory_impl(&storage, None, maps.to_str().unwrap().to_string(), None).unwrap();
        assert!(backup_path.exists());

        // Simulate atomic backup failure when adding a new exclusion (e.g. disk full / read-only target).
        storage.set_fail_backup_write_for_test(true);
        let err = add_exclusion_impl(
            &storage,
            Some(sink.as_ref()),
            dir.id,
            ExclusionKind::Dir,
            "secret".into(),
        )
        .unwrap_err();
        assert!(!err.message.is_empty());
        assert!(
            backup_stale_marker_path(&backup_path).exists(),
            "stale marker must be persisted when backup refresh fails"
        );
        dir.id
    };

    // Crash + DB corruption: recovery MUST NOT silently resume with the stale backup missing "secret".
    std::fs::write(&db_path, b"CORRUPT_DB_WITH_STALE_BACKUP").unwrap();
    let recovered =
        open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
    assert!(recovered.recovered_from_corruption);
    assert!(recovered.scanning_paused_for_confirmation);
    assert!(recovered
        .storage
        .read(get_scanning_paused_reason)
        .unwrap()
        .is_some());
    assert!(sink
        .notifications
        .lock()
        .unwrap()
        .iter()
        .any(|n| n.code == "SCANNING_PAUSED"));

    let watcher = Arc::new(
        LibraryWatcher::start(
            recovered.storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            Arc::clone(&sink) as Arc<dyn EventSink>,
        )
        .unwrap(),
    );
    watcher.start_all_with_reporting();
    assert!(recovered
        .storage
        .read(|conn| list_files_by_dir(conn, dir_id))
        .unwrap()
        .is_empty());
    assert_eq!(
        rescan_directory_impl(&recovered.storage, Some(&watcher), dir_id)
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );

    // Also verify real OS permission failure on Windows (read-only backup file) produces identical protection.
    #[cfg(windows)]
    {
        let ws_ro = temp_workspace("xms_g10_ro_backup_win");
        let maps_ro = ws_ro.join("maps");
        write_xmind_file(
            &maps_ro.join("secret/hidden.xmind"),
            &[("s1", "Main", FixtureTopic::simple("h1", "WinSecret"))],
        );
        let db_ro = ws_ro.join("ro.db");
        let backup_ro = ws_ro.join("ro.config-backup.json");
        {
            let opened = open_storage_with_recovery(&db_ro, &backup_ro, None).unwrap();
            let dir = add_directory_impl(
                &opened.storage,
                None,
                maps_ro.to_str().unwrap().to_string(),
                None,
            )
            .unwrap();
            let orig_perms = std::fs::metadata(&backup_ro).unwrap().permissions();
            let mut ro_perms = orig_perms.clone();
            ro_perms.set_readonly(true);
            std::fs::set_permissions(&backup_ro, ro_perms).unwrap();

            assert!(add_exclusion_impl(
                &opened.storage,
                None,
                dir.id,
                ExclusionKind::Dir,
                "secret".into(),
            )
            .is_err());
            assert!(backup_stale_marker_path(&backup_ro).exists());
            std::fs::set_permissions(&backup_ro, orig_perms).unwrap();
        }
        std::fs::write(&db_ro, b"CORRUPT_WIN_RO").unwrap();
        let rec_ro = open_storage_with_recovery(&db_ro, &backup_ro, None).unwrap();
        assert!(rec_ro.scanning_paused_for_confirmation);

        let _ = std::fs::remove_dir_all(&ws_ro);
    }

    let recovered_dirs = recovered.storage.read(list_directories).unwrap();
    assert_eq!(recovered_dirs.len(), 1);
    let recovered_dir_id = recovered_dirs[0].id;
    assert_eq!(recovered_dir_id, dir_id);
    assert!(backup_stale_marker_path(&backup_path).exists());

    // Re-add missing exclusion and confirm recovery -> clears stale marker and safely resumes scanning.
    add_exclusion_impl(
        &recovered.storage,
        Some(sink.as_ref()),
        recovered_dir_id,
        ExclusionKind::Dir,
        "secret".into(),
    )
    .unwrap();
    rescan_directory_impl(&recovered.storage, Some(&watcher), 0).unwrap();
    assert!(!backup_stale_marker_path(&backup_path).exists());

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        let st = watcher.indexing_status().unwrap();
        let files = recovered
            .storage
            .read(|conn| list_files_by_dir(conn, recovered_dir_id))
            .unwrap();
        if st.paused_reason.is_none() && st.state == IndexingState::Idle && files.len() == 2 {
            assert!(
                files
                    .iter()
                    .find(|f| f.rel_path == "secret/hidden.xmind")
                    .unwrap()
                    .excluded
            );
            assert!(
                !files
                    .iter()
                    .find(|f| f.rel_path == "public/visible.xmind")
                    .unwrap()
                    .excluded
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "confirmed resume after stale backup recovery did not finish: status={st:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn gate_g10_crash_between_db_commit_and_backup_refresh_keeps_stale_and_pauses_recovery() {
    let ws = temp_workspace("xms_g10_crash_window");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("public/visible.xmind"),
        &[("s1", "Main", FixtureTopic::simple("v1", "VisibleTopic"))],
    );
    write_xmind_file(
        &maps.join("secret/hidden.xmind"),
        &[("s1", "Main", FixtureTopic::simple("h1", "PrivateTopic"))],
    );

    let db_path = ws.join("crash_window.db");
    let backup_path = ws.join("crash_window.config-backup.json");
    let sink = Arc::new(CaptureSink::default());

    let (dir_id, initial_backup_json) = {
        let opened =
            open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
        let storage = opened.storage;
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
                Arc::clone(&sink) as Arc<dyn EventSink>,
            )
            .unwrap(),
        );

        let dir = add_directory_impl(
            &storage,
            Some(&watcher),
            maps.to_str().unwrap().to_string(),
            Some("CrashWin".into()),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let st = watcher.indexing_status().unwrap();
            let files = storage
                .read(|conn| list_files_by_dir(conn, dir.id))
                .unwrap();
            if watcher.is_watching(dir.id) && st.state == IndexingState::Idle && files.len() == 2 {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "watcher did not finish initial watch and scan: status={st:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let initial_backup_json = std::fs::read_to_string(&backup_path).unwrap();
        assert!(!backup_stale_marker_path(&backup_path).exists());

        // Inject interruption AFTER pre-write `.stale` + DB commit, BEFORE atomic backup refresh.
        storage.set_abort_before_backup_for_test(true);
        let err = add_exclusion_impl(
            &storage,
            Some(sink.as_ref()),
            dir.id,
            ExclusionKind::Dir,
            "secret".into(),
        )
        .unwrap_err();
        assert!(!err.message.is_empty());

        // Verify `.stale` is already on disk, DB committed the exclusion, and backup file was NOT updated.
        assert!(
            backup_stale_marker_path(&backup_path).exists(),
            "pre-write stale marker must exist before DB commit"
        );
        assert_eq!(
            storage
                .read(|conn| list_exclusions(conn, Some(dir.id)))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(&backup_path).unwrap(),
            initial_backup_json
        );

        // Also verify disabling a directory still unwatches even when backup refresh fails.
        assert!(watcher.is_watching(dir.id));
        assert!(toggle_directory_impl(&storage, Some(&watcher), dir.id, false).is_err());
        assert!(!watcher.is_watching(dir.id));

        watcher.shutdown();
        (dir.id, initial_backup_json)
    };

    // Backup still reflects pre-exclusion snapshot; `.stale` marker remains on disk.
    assert_eq!(
        std::fs::read_to_string(&backup_path).unwrap(),
        initial_backup_json
    );
    assert!(backup_stale_marker_path(&backup_path).exists());

    // Now simulate DB corruption and run real startup recovery.
    std::fs::write(&db_path, b"CORRUPT_DB_IN_CRASH_WINDOW").unwrap();
    let recovered =
        open_storage_with_recovery(&db_path, &backup_path, Some(sink.as_ref())).unwrap();
    assert!(recovered.recovered_from_corruption);
    assert!(
        recovered.scanning_paused_for_confirmation,
        "recovery MUST pause scanning when pre-write .stale marker is present"
    );
    assert!(recovered
        .storage
        .read(get_scanning_paused_reason)
        .unwrap()
        .is_some());
    assert!(sink
        .notifications
        .lock()
        .unwrap()
        .iter()
        .any(|n| n.code == "SCANNING_PAUSED"));

    // Verify scanning cannot be triggered while paused.
    let watcher = Arc::new(
        LibraryWatcher::start(
            recovered.storage.clone(),
            WatcherConfig {
                debounce_ms: 80,
                max_dirty_paths: 16,
                scanner: ScannerConfig {
                    sharing_retry_delays_ms: [10, 20, 30],
                },
            },
            Arc::clone(&sink) as Arc<dyn EventSink>,
        )
        .unwrap(),
    );
    watcher.start_all_with_reporting();
    assert!(recovered
        .storage
        .read(|conn| list_files_by_dir(conn, dir_id))
        .unwrap()
        .is_empty());
    assert_eq!(
        rescan_directory_impl(&recovered.storage, Some(&watcher), dir_id)
            .unwrap_err()
            .code,
        ErrorCode::Busy
    );

    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}
