use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use xmapseek_lib::dto::{
    AppNotificationEvent, SemanticConfig, SemanticProgressEvent, SemanticProvider, TopicKind,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::semantic::worker::{
    QueryActivityGate, SemanticEventSink, SemanticWorker, WorkerConfig,
};
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, Purpose};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::count_vector_coverage;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::Storage;

#[derive(Default)]
struct CaptureSemanticSink {
    progress: Mutex<Vec<SemanticProgressEvent>>,
    notifications: Mutex<Vec<AppNotificationEvent>>,
}

impl SemanticEventSink for CaptureSemanticSink {
    fn emit_semantic_progress(&self, event: SemanticProgressEvent) {
        self.progress.lock().unwrap().push(event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.notifications.lock().unwrap().push(event);
    }
}

struct FlakyEmbedder {
    spec: ModelSpec,
    fail_remaining: AtomicUsize,
    fatal: bool,
    calls: AtomicUsize,
    batch_sizes: Mutex<Vec<usize>>,
}

impl FlakyEmbedder {
    fn new(model_id: &str, fail_count: usize, fatal: bool) -> Self {
        Self {
            spec: ModelSpec {
                model_id: model_id.into(),
                provider: SemanticProvider::Onnx,
                tier: None,
                display_name: "Flaky".into(),
                dim: 2,
                max_tokens: 128,
                locality: Locality::LocalOnnx,
                schema_version: 1,
            },
            fail_remaining: AtomicUsize::new(fail_count),
            fatal,
            calls: AtomicUsize::new(0),
            batch_sizes: Mutex::new(Vec::new()),
        }
    }
}

impl Embedder for FlakyEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.batch_sizes.lock().unwrap().push(texts.len());
        let rem = self.fail_remaining.load(Ordering::SeqCst);
        if rem > 0 {
            self.fail_remaining.fetch_sub(1, Ordering::SeqCst);
            if self.fatal {
                return Err(AppError::new(
                    ErrorCode::ProviderError,
                    "OpenAI authentication failed (HTTP 401)",
                ));
            }
            return Err(AppError::new(
                ErrorCode::Timeout,
                "Transient provider timeout",
            ));
        }
        Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
    }
}

fn seed_topics(storage: &Storage, count: usize, model_id: &str) {
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "WorkerTest".into(),
                    dim: 2,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/WorkerTest", None)?.id)
        })
        .unwrap();

    let children: Vec<ParsedTopic> = (0..count)
        .map(|i| ParsedTopic {
            id: format!("t{i}"),
            kind: TopicKind::Attached,
            title: format!("Node {i}"),
            notes_plain: String::new(),
            labels: vec![],
            children: vec![],
        })
        .collect();
    let parsed = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "ROOT".into(),
                kind: TopicKind::Root,
                title: "Root".into(),
                notes_plain: String::new(),
                labels: vec![],
                children,
            },
        }],
    };
    let flat = flatten_parsed_file("w", &parsed, &ParserLimits::default()).unwrap();
    apply_file_diff(
        storage,
        &FileMetaInput {
            dir_id,
            rel_path: "w.xmind".into(),
            rel_key: "w.xmind".into(),
            subdir: String::new(),
            file_name: "w.xmind".into(),
            file_stem: "w".into(),
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("hw".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat,
    )
    .unwrap();
}

#[test]
fn worker_batches_at_most_16_yields_to_queries_and_trips_circuit_breaker() {
    let storage = Storage::open_in_memory().unwrap();
    let model_id = "onnx:worker-test@1#s1";
    seed_topics(&storage, 25, model_id); // 26 total topics (root + 25)

    let gate = QueryActivityGate::new();
    let sink = Arc::new(CaptureSemanticSink::default());
    let worker = SemanticWorker::start(
        storage.clone(),
        WorkerConfig {
            batch_size: 16,
            circuit_threshold: 3,
            circuit_cooldown: Duration::from_millis(80),
            idle_poll_interval: Duration::from_secs(30),
            yield_wait: Duration::from_millis(20),
        },
        gate.clone(),
        sink.clone(),
    );

    // 1. Query preemption: while query guard is held, run_once_sync yields without calling embedder.
    let emb = Arc::new(FlakyEmbedder::new(model_id, 0, false));
    worker.set_embedder(Some(emb.clone()));
    {
        let _guard = gate.enter();
        assert_eq!(gate.active_count(), 1);
        assert!(!worker.run_once_sync());
    }

    // 2. Drain batches: must respect batch <= 16 (26 topics -> 16 + 10).
    let steps = worker.drain_sync();
    assert!(steps >= 2);
    let sizes = emb.batch_sizes.lock().unwrap().clone();
    assert!(sizes.iter().all(|&s| s <= 16));
    let (ready, eligible) = storage
        .read(|conn| count_vector_coverage(conn, Some(model_id)))
        .unwrap();
    assert_eq!(ready, eligible);
    assert_eq!(eligible, 26);

    // 3. Circuit breaker: 3 consecutive transient failures open circuit, then probe recovers after cooldown.
    let storage2 = Storage::open_in_memory().unwrap();
    seed_topics(&storage2, 3, model_id);
    let worker2 = SemanticWorker::start(
        storage2.clone(),
        WorkerConfig {
            batch_size: 16,
            circuit_threshold: 3,
            circuit_cooldown: Duration::from_millis(90),
            idle_poll_interval: Duration::from_millis(15),
            yield_wait: Duration::from_millis(20),
        },
        QueryActivityGate::new(),
        sink.clone(),
    );
    let flaky = Arc::new(FlakyEmbedder::new(model_id, 3, false));
    worker2.set_embedder(Some(flaky.clone()));

    // Wait for 3 failures -> circuit open -> cooldown -> 1 probe -> success!
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let (r, e) = storage2
            .read(|conn| count_vector_coverage(conn, Some(model_id)))
            .unwrap();
        if r == e && e == 4 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out waiting for circuit breaker recovery"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(flaky.calls.load(Ordering::SeqCst) >= 4);

    // 4. Fatal 401 error pauses immediately without retrying.
    let storage3 = Storage::open_in_memory().unwrap();
    seed_topics(&storage3, 2, model_id);
    let worker3 = SemanticWorker::start(
        storage3,
        WorkerConfig {
            batch_size: 16,
            circuit_threshold: 3,
            circuit_cooldown: Duration::from_millis(20),
            idle_poll_interval: Duration::from_millis(15),
            yield_wait: Duration::from_millis(20),
        },
        QueryActivityGate::new(),
        sink.clone(),
    );
    let fatal_emb = Arc::new(FlakyEmbedder::new(model_id, 10, true));
    worker3.set_embedder(Some(fatal_emb.clone()));
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(fatal_emb.calls.load(Ordering::SeqCst), 1);
    assert!(worker3.snapshot().paused_fatal);

    let _ = SemanticConfig {
        provider: SemanticProvider::Off,
        onnx_tier: None,
        base_url: None,
        model: None,
        cloud_consent: None,
    };
    worker.shutdown();
    worker2.shutdown();
    worker3.shutdown();
}
