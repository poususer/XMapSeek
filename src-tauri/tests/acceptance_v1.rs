mod fixtures;

use std::sync::Arc;
use std::time::Duration;

use fixtures::{build_high_ratio_zip, build_zip, temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::library::{add_exclusion_impl, remove_exclusion_impl};
use xmapseek_lib::commands::search::search_with_semantic_impl;
use xmapseek_lib::commands::tree::{
    copy_branch_markdown_impl, get_local_tree_impl, get_outline_impl, open_file_and_locate_impl,
};
use xmapseek_lib::desktop::clipboard::MemoryClipboard;
use xmapseek_lib::desktop::keystore::{Keystore, MemoryKeystore};
use xmapseek_lib::desktop::locate::{
    ClipboardBackup, ClipboardProbe, LocateConfig, LocateCoordinator, LocatePlatform,
    MemoryFileOpener, WindowSnapshot,
};
use xmapseek_lib::dto::{
    ClipboardOutcome, DegradedReason, ExclusionKind, LocateOutcome, ModelTier, SearchMode,
    SearchRequest, SemanticConfig, SemanticProvider,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFormat, Parser, XmindParser};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::{search_with_options, SemanticSearchContext};
use xmapseek_lib::semantic::download::DownloadConfig;
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::semantic::manifest::ModelManifest;
use xmapseek_lib::semantic::worker::WorkerConfig;
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, Purpose};
use xmapseek_lib::storage::files::list_files_by_dir;
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{
    backup_user_config, open_storage_with_recovery, redact_log_message, DesktopLifecycle,
    HotkeyCoordinator, MemoryHotkeyBackend, WindowAction,
};

struct SlowTimeoutEmbedder(ModelSpec);

impl Embedder for SlowTimeoutEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.0
    }
    fn embed(&self, _purpose: Purpose, _texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        std::thread::sleep(Duration::from_millis(120));
        Ok(vec![vec![1.0, 0.0, 0.0]])
    }
}

struct MockWinPlat;
impl LocatePlatform for MockWinPlat {
    fn is_windows(&self) -> bool {
        true
    }
    fn probe_clipboard(&self) -> Result<ClipboardProbe, AppError> {
        Ok(ClipboardProbe {
            seq: 5,
            content: ClipboardBackup::Text("saved".into()),
        })
    }
    fn clipboard_seq(&self) -> u32 {
        5
    }
    fn write_clipboard_text(&self, _: &str) -> Result<u32, AppError> {
        Ok(6)
    }
    fn clear_clipboard(&self) -> Result<(), AppError> {
        Ok(())
    }
    fn list_visible_windows(&self) -> Result<Vec<WindowSnapshot>, AppError> {
        Ok(vec![WindowSnapshot {
            id: 1,
            process_name: "XMind.exe".into(),
            title: "alpha.xmind".into(),
            is_foreground: true,
        }])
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
fn acceptance_v1_end_to_end_gates_g1_through_g11() {
    // G1: JSON strict priority + Zip Bomb refusal
    let conflict_zip = build_zip(&[
        (
            "content.json",
            br#"[{"id":"s1","title":"Main","rootTopic":{"id":"r1","title":"JSONWins"}}]"#,
        ),
        (
            "content.xml",
            br#"<xmap-content><sheet id="s1"><title>Main</title><topic id="r1"><title>XMLShouldLose</title></topic></sheet></xmap-content>"#,
        ),
    ]);
    let parser = XmindParser::with_limits(ParserLimits::default());
    let parsed = parser.parse_bytes(&conflict_zip).unwrap();
    assert_eq!(parsed.format, ParsedFormat::Json);
    assert_eq!(parsed.sheets[0].root.title, "JSONWins");
    let bomb = build_high_ratio_zip("content.json", 4 * 1024 * 1024);
    assert_eq!(
        parser.parse_bytes(&bomb).unwrap_err().code,
        ErrorCode::ArchiveLimit
    );

    // G3 + G4 + G8: multi-dir, exclusions across ALL 5 commands, lexical CJK/pinyin, markdown copy
    let ws = temp_workspace("xms_accept_v1");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("a/alpha.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "思维导图",
                "FastAPI 100% _ready_",
                vec!["v1"],
                vec![FixtureTopic::simple("c1", "中文检索")],
            ),
        )],
    );
    write_xmind_file(
        &maps.join("ab/beta.xmind"),
        &[("s1", "Main", FixtureTopic::simple("b1", "BetaKeep"))],
    );

    let db_path = ws.join("accept.db");
    let backup_path = ws.join("accept.config-backup.json");
    let storage = Storage::open(&db_path).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let files = storage
        .read(|conn| list_files_by_dir(conn, dir.id))
        .unwrap();
    let alpha_id = files
        .iter()
        .find(|f| f.rel_path == "a/alpha.xmind")
        .unwrap()
        .id;

    let cancel = SearchCancellation::new();
    let mgr = SemanticManager::with_dependencies(
        storage.clone(),
        ws.join("models"),
        ModelManifest::load_embedded().unwrap(),
        Arc::new(MemoryKeystore::unavailable()),
        Arc::new(NoopManagerSink),
        WorkerConfig::default(),
        DownloadConfig::default(),
    )
    .unwrap();

    // G6: Keychain unavailable -> KEYCHAIN_UNAVAILABLE, never plaintext fallback
    assert_eq!(
        mgr.configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some("https://api.openai.com/v1".into()),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(true),
        })
        .unwrap_err()
        .code,
        ErrorCode::KeychainUnavailable
    );

    // G4: swdt -> 思维导图
    let swdt_hit = search_with_semantic_impl(
        &storage,
        &cancel,
        &mgr,
        SearchRequest {
            query: "swdt".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
    )
    .unwrap();
    assert_eq!(swdt_hit.total, 1);

    // G7: Timeout degrades cleanly to lexical with degraded.reason = Timeout
    let slow_ctx = SemanticSearchContext {
        embedder: Some(Arc::new(SlowTimeoutEmbedder(ModelSpec {
            model_id: "slow".into(),
            provider: SemanticProvider::Onnx,
            tier: Some(ModelTier::Fast),
            display_name: "Slow".into(),
            dim: 3,
            max_tokens: 64,
            locality: Locality::LocalOnnx,
            schema_version: 1,
        }))),
        unavailable_reason: None,
        query_gate: None,
        budget: Duration::from_millis(20),
    };
    let degraded = search_with_options(
        &storage,
        &SearchRequest {
            query: "中文检索".into(),
            mode: SearchMode::Hybrid,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
        SearchCancellation::noop_token(),
        false,
        Some(&slow_ctx),
    )
    .unwrap();
    assert_eq!(degraded.total, 1);
    assert_eq!(degraded.degraded.unwrap().reason, DegradedReason::Timeout);

    // G3 exclusion checks across all 5 file-scoped commands: search/tree/outline/copy/open
    let ex = add_exclusion_impl(&storage, None, dir.id, ExclusionKind::Dir, "a".into()).unwrap();
    assert_eq!(
        search_with_semantic_impl(
            &storage,
            &cancel,
            &mgr,
            SearchRequest {
                query: "BetaKeep".into(),
                mode: SearchMode::Lexical,
                limit: Some(10),
                offset: Some(0),
                path_filters: None,
                file_id: None,
                request_id: None,
            }
        )
        .unwrap()
        .total,
        1
    );
    assert_eq!(
        search_with_semantic_impl(
            &storage,
            &cancel,
            &mgr,
            SearchRequest {
                query: "思维导图".into(),
                mode: SearchMode::Lexical,
                limit: Some(10),
                offset: Some(0),
                path_filters: None,
                file_id: None,
                request_id: None,
            }
        )
        .unwrap()
        .total,
        0
    );
    assert_eq!(
        get_local_tree_impl(&storage, alpha_id, "root", None)
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        get_outline_impl(&storage, alpha_id).unwrap_err().code,
        ErrorCode::NotFound
    );
    let cb = MemoryClipboard::new();
    assert_eq!(
        copy_branch_markdown_impl(&storage, &cb, alpha_id, "root")
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let coord = LocateCoordinator::new();
    let opener = MemoryFileOpener::new();
    assert_eq!(
        open_file_and_locate_impl(
            &storage,
            &coord,
            &opener,
            &MockWinPlat,
            None,
            alpha_id,
            "root",
            false,
            &LocateConfig::default(),
        )
        .unwrap_err()
        .code,
        ErrorCode::NotFound
    );

    // Remove exclusion restores all 5 commands
    remove_exclusion_impl(&storage, None, ex.id).unwrap();
    assert!(copy_branch_markdown_impl(&storage, &cb, alpha_id, "root").is_ok());
    let open_res = open_file_and_locate_impl(
        &storage,
        &coord,
        &opener,
        &MockWinPlat,
        None,
        alpha_id,
        "root",
        true,
        &LocateConfig {
            poll_interval: Duration::from_millis(1),
            poll_timeout: Duration::from_millis(5),
            ctrl_f_wait: Duration::from_millis(1),
            post_enter_wait: Duration::from_millis(1),
            restore_retry_window: Duration::from_millis(5),
            restore_retry_interval: Duration::from_millis(1),
        },
    )
    .unwrap();
    assert_eq!(open_res.locate, LocateOutcome::Aborted); // seq changed during write in stateless mock
    assert_eq!(open_res.clipboard, ClipboardOutcome::Changed);

    // G9: Hotkey & lifecycle
    let hk = HotkeyCoordinator::new(Arc::new(MemoryHotkeyBackend::new()));
    hk.init_startup("Alt+Space", None).unwrap();
    let mut lc = DesktopLifecycle::default();
    assert_eq!(lc.on_escape_pressed(), WindowAction::Hide);

    // G10: Config backup + corruption quarantine
    backup_user_config(&storage, &backup_path).unwrap();
    mgr.shutdown();
    drop(mgr);
    drop(storage);
    // Allow any detached timed-out semantic search thread from the G7 step to finish releasing its reader.
    std::thread::sleep(Duration::from_millis(160));
    std::fs::write(&db_path, b"BAD_DB_BYTES").unwrap();
    let rec = open_storage_with_recovery(&db_path, &backup_path, None).unwrap();
    assert!(rec.recovered_from_corruption);
    assert!(Keystore::get_api_key(&MemoryKeystore::new())
        .unwrap()
        .is_none());

    // G11: Redaction check
    let scrubbed = redact_log_message("Bearer secret_tok sk-abcdef123456 C:\\Users\\foo\\a.xmind");
    assert!(!scrubbed.contains("secret_tok"));
    assert!(!scrubbed.contains("sk-abcdef123456"));
    assert!(!scrubbed.contains("Users\\foo"));

    let _ = std::fs::remove_dir_all(&ws);
}
