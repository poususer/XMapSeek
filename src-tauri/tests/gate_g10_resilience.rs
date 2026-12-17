mod fixtures;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use rusqlite::Connection;
use xmapseek_lib::commands::library::{
    add_directory_impl, add_exclusion_impl, rescan_directory_impl, toggle_directory_impl,
};
use xmapseek_lib::commands::search::search_with_semantic_impl;
use xmapseek_lib::commands::semantic::configure_semantic_impl;
use xmapseek_lib::commands::tree::get_local_tree_impl;
use xmapseek_lib::desktop::keystore::MemoryKeystore;
use xmapseek_lib::dto::{
    AppNotificationEvent, ExclusionKind, FilesChangedEvent, IndexingProgressEvent, IndexingState,
    NotificationLevel, SearchMode, SearchRequest, SemanticConfig, SemanticProvider, Settings,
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
use xmapseek_lib::storage::settings::get_scanning_paused_reason;
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{backup_user_config, open_storage_with_recovery, StartupNoticeBuffer};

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
