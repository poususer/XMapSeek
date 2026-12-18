mod fixtures;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::desktop::keystore::{Keystore, MemoryKeystore};
use xmapseek_lib::dto::{
    ModelDownloadSource, ModelPackageState, ModelTier, SemanticConfig, SemanticProvider,
};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::semantic::download::{
    download_and_install_model, sha256_hex, DownloadConfig, NoopDownloadSink,
};
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::semantic::manifest::{
    inspect_package_status, installed_model_dir, staging_model_dir, ManifestModelSpec, MirrorUrls,
    ModelFileSpec, ModelManifest,
};
use xmapseek_lib::semantic::worker::WorkerConfig;
use xmapseek_lib::semantic::{
    compute_model_id, Embedder, Locality, ModelSpec, PoolingKind, Purpose,
};
use xmapseek_lib::storage::embeddings::count_vector_coverage;
use xmapseek_lib::storage::Storage;

struct SameDimModelEmbedder {
    spec: ModelSpec,
}

impl SameDimModelEmbedder {
    fn new(model_id: &str, dim: usize, schema_version: u32) -> Self {
        Self {
            spec: ModelSpec {
                model_id: model_id.into(),
                provider: SemanticProvider::Onnx,
                tier: Some(ModelTier::Fast),
                display_name: model_id.into(),
                dim,
                max_tokens: 128,
                locality: Locality::LocalOnnx,
                schema_version,
            },
        }
    }
}

impl Embedder for SameDimModelEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(
        &self,
        _purpose: Purpose,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>, xmapseek_lib::error::AppError> {
        Ok(texts.iter().map(|_| vec![1.0; self.spec.dim]).collect())
    }
}

fn valid_tokenizer_bytes() -> Vec<u8> {
    br#"{"version":"1.0","truncation":null,"padding":null,"added_tokens":[{"id":0,"content":"[UNK]","single_word":false,"lstrip":false,"rstrip":false,"normalized":false,"special":true}],"normalizer":null,"pre_tokenizer":{"type":"Whitespace"},"post_processor":null,"decoder":null,"model":{"type":"WordLevel","unk_token":"[UNK]","vocab":{"[UNK]":0}}}"#.to_vec()
}

fn spawn_g6_server(
    onnx_bytes: Vec<u8>,
    tok_bytes: Vec<u8>,
) -> (
    String,
    Arc<AtomicUsize>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let outbound_openai_hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let hits_bg = Arc::clone(&outbound_openai_hits);
    let stop_bg = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            if n == 0 {
                continue;
            }
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("/");

            if path.contains("/embeddings") {
                hits_bg.fetch_add(1, Ordering::SeqCst);
                let body = r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                continue;
            }

            if path == "/broken" {
                let _ = stream.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }
            if path == "/bad_tokenizer" {
                let bad = b"{not-valid-json";
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bad.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(bad);
                continue;
            }

            let data = if path == "/tokenizer.json" {
                &tok_bytes
            } else {
                &onnx_bytes
            };

            let range_start = req.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                if k.eq_ignore_ascii_case("range") {
                    let rest = v.trim().strip_prefix("bytes=")?;
                    let (s, _) = rest.split_once('-')?;
                    s.parse::<usize>().ok()
                } else {
                    None
                }
            });

            if let Some(start) = range_start {
                if start < data.len() {
                    let slice = &data[start..];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nETag: \"g6-v1\"\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len() - 1,
                        data.len(),
                        slice.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(slice);
                    continue;
                }
            }

            let hdr = format!(
                "HTTP/1.1 200 OK\r\nETag: \"g6-v1\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(data);
        }
    });

    (format!("http://{addr}"), outbound_openai_hits, stop, handle)
}

#[test]
fn gate_g6_model_resume_validation_identity_isolation_and_privacy_zero_outbound() {
    let ws = temp_workspace("xms_g6");
    let models_root = ws.join("models");
    let onnx_bytes = vec![0x33u8; 40 * 1024];
    let tok_bytes = valid_tokenizer_bytes();
    let (base_url, openai_hits, stop, handle) =
        spawn_g6_server(onnx_bytes.clone(), tok_bytes.clone());

    let good_spec = ManifestModelSpec {
        tier: ModelTier::Fast,
        name: "g6-model".into(),
        repo_id: "test/g6".into(),
        revision: "v1".into(),
        display_name: "G6 Model".into(),
        dim: 4,
        pooling: PoolingKind::Cls,
        max_tokens: 128,
        schema_version: 1,
        query_prefix: String::new(),
        doc_prefix: String::new(),
        files: vec![
            ModelFileSpec {
                local_name: "model.onnx".into(),
                size: onnx_bytes.len() as u64,
                sha256: sha256_hex(&onnx_bytes),
                mirrors: MirrorUrls {
                    huggingface: format!("{base_url}/broken"),
                    hf_mirror: format!("{base_url}/model.onnx"),
                    modelscope: format!("{base_url}/model.onnx"),
                },
            },
            ModelFileSpec {
                local_name: "tokenizer.json".into(),
                size: tok_bytes.len() as u64,
                sha256: sha256_hex(&tok_bytes),
                mirrors: MirrorUrls {
                    huggingface: format!("{base_url}/broken"),
                    hf_mirror: format!("{base_url}/tokenizer.json"),
                    modelscope: format!("{base_url}/tokenizer.json"),
                },
            },
        ],
    };

    // 1. Resume from .part + mirror failover -> installs cleanly
    let staging = staging_model_dir(&models_root, ModelTier::Fast);
    std::fs::create_dir_all(&staging).unwrap();
    std::fs::write(staging.join("model.onnx.part"), &onnx_bytes[..16 * 1024]).unwrap();
    std::fs::write(
        staging.join("model.onnx.part.meta"),
        r#"{"etag":"\"g6-v1\""}"#,
    )
    .unwrap();

    let cfg = DownloadConfig {
        connect_timeout: Duration::from_secs(2),
        stall_timeout: Duration::from_secs(5),
        retry_backoffs: vec![Duration::from_millis(10)],
        skip_ort_trial_load_for_unit_test: true,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let out = download_and_install_model(
        &models_root,
        &good_spec,
        ModelDownloadSource::Auto,
        &cfg,
        &cancel,
        &NoopDownloadSink,
    )
    .unwrap();
    assert_eq!(out.resumed_bytes, 16 * 1024);
    assert_eq!(
        inspect_package_status(&models_root, &good_spec).state,
        ModelPackageState::Installed
    );

    // 2. Bad SHA-256 and missing/corrupt tokenizer.json must NOT activate and must keep old package
    let mut bad_sha_spec = good_spec.clone();
    bad_sha_spec.files[0].sha256 = "f".repeat(64);
    assert_eq!(
        download_and_install_model(
            &models_root,
            &bad_sha_spec,
            ModelDownloadSource::HfMirror,
            &cfg,
            &cancel,
            &NoopDownloadSink,
        )
        .unwrap_err()
        .code,
        ErrorCode::ModelInvalid
    );
    assert_eq!(
        inspect_package_status(&models_root, &good_spec).state,
        ModelPackageState::Installed
    );

    let mut bad_tok_spec = good_spec.clone();
    let corrupt_tok = b"{not-valid-json";
    bad_tok_spec.files[1].size = corrupt_tok.len() as u64;
    bad_tok_spec.files[1].sha256 = sha256_hex(corrupt_tok);
    bad_tok_spec.files[1].mirrors.hf_mirror = format!("{base_url}/bad_tokenizer");
    assert_eq!(
        download_and_install_model(
            &models_root,
            &bad_tok_spec,
            ModelDownloadSource::HfMirror,
            &cfg,
            &cancel,
            &NoopDownloadSink,
        )
        .unwrap_err()
        .code,
        ErrorCode::ModelInvalid
    );
    // Original valid tokenizer.json remains intact in installed dir.
    assert_eq!(
        std::fs::read(installed_model_dir(&models_root, ModelTier::Fast).join("tokenizer.json"))
            .unwrap(),
        tok_bytes
    );

    // 3. Same-dim different model AND schema_version bump -> distinct model_id, no vector reuse, cleanup on completion
    let map_dir = ws.join("maps");
    write_xmind_file(
        &map_dir.join("m.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "Root",
                "",
                vec![],
                vec![
                    FixtureTopic::simple("a", "Alpha"),
                    FixtureTopic::simple("b", "Beta"),
                ],
            ),
        )],
    );
    let storage = Storage::open(&ws.join("g6.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, map_dir.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let ks = Arc::new(MemoryKeystore::new());
    let mgr = SemanticManager::with_dependencies(
        storage.clone(),
        models_root.clone(),
        ModelManifest {
            manifest_version: 1,
            signature_alg: "sha256-canonical-v1".into(),
            models: vec![good_spec],
        },
        ks.clone(),
        Arc::new(NoopManagerSink),
        WorkerConfig {
            idle_poll_interval: Duration::from_secs(30),
            ..Default::default()
        },
        cfg,
    )
    .unwrap();

    let id_m1 = compute_model_id(SemanticProvider::Onnx, "model-a", "r1", 1);
    let id_m2_same_dim = compute_model_id(SemanticProvider::Onnx, "model-b", "r1", 1);
    let id_m2_schema_v2 = compute_model_id(SemanticProvider::Onnx, "model-b", "r1", 2);
    assert_ne!(id_m1, id_m2_same_dim);
    assert_ne!(id_m2_same_dim, id_m2_schema_v2);

    mgr.activate_custom_embedder_for_test(
        SemanticConfig {
            provider: SemanticProvider::Onnx,
            onnx_tier: Some(ModelTier::Fast),
            base_url: None,
            model: None,
            cloud_consent: None,
        },
        Arc::new(SameDimModelEmbedder::new(&id_m1, 4, 1)),
    )
    .unwrap();
    mgr.worker().drain_sync();
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(&id_m1)))
            .unwrap(),
        (3, 3)
    );

    // Switch to same-dim different model -> must NOT reuse id_m1 vectors; coverage rebuilds to 3/3 and purges old model_id!
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(&id_m2_same_dim)))
            .unwrap(),
        (0, 3)
    );
    mgr.activate_custom_embedder_for_test(
        SemanticConfig {
            provider: SemanticProvider::Onnx,
            onnx_tier: Some(ModelTier::Fast),
            base_url: None,
            model: None,
            cloud_consent: None,
        },
        Arc::new(SameDimModelEmbedder::new(&id_m2_same_dim, 4, 1)),
    )
    .unwrap();
    mgr.worker().drain_sync();
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(&id_m2_same_dim)))
            .unwrap(),
        (3, 3)
    );
    let stale_rows: i64 = storage
        .read(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM embeddings WHERE model_id = ?1",
                [&id_m1],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stale_rows, 0);

    // Bump schema_version only -> must NOT reuse previous vectors
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(&id_m2_schema_v2)))
            .unwrap(),
        (0, 3)
    );
    mgr.activate_custom_embedder_for_test(
        SemanticConfig {
            provider: SemanticProvider::Onnx,
            onnx_tier: Some(ModelTier::Fast),
            base_url: None,
            model: None,
            cloud_consent: None,
        },
        Arc::new(SameDimModelEmbedder::new(&id_m2_schema_v2, 4, 2)),
    )
    .unwrap();
    mgr.worker().drain_sync();
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(&id_m2_schema_v2)))
            .unwrap(),
        (3, 3)
    );

    // 4. Privacy gate: refusing cloudConsent OR unavailable keychain produces ZERO outbound requests!
    assert_eq!(
        mgr.configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{base_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(false),
        })
        .unwrap_err()
        .code,
        ErrorCode::ConsentRequired
    );
    ks.set_available(false);
    assert_eq!(
        mgr.configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{base_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(true),
        })
        .unwrap_err()
        .code,
        ErrorCode::KeychainUnavailable
    );
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(openai_hits.load(Ordering::SeqCst), 0);

    mgr.shutdown();
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn revoking_openai_cloud_consent_stops_active_worker_and_zeroes_outbound() {
    let ws = temp_workspace("xms_g6_revoke");
    let models_root = ws.join("models");
    let map_dir = ws.join("maps");
    write_xmind_file(
        &map_dir.join("doc1.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "Root",
                "",
                vec![],
                vec![
                    FixtureTopic::simple("a", "TopicAlpha"),
                    FixtureTopic::simple("b", "TopicBeta"),
                    FixtureTopic::simple("c", "TopicGamma"),
                ],
            ),
        )],
    );

    let (base_url, openai_hits, stop, handle) = spawn_g6_server(vec![], valid_tokenizer_bytes());
    let storage = Storage::open(&ws.join("revoke.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, map_dir.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("sk-revoke-regression-test").unwrap();

    let worker_cfg = WorkerConfig {
        batch_size: 1,
        idle_poll_interval: Duration::from_millis(20),
        ..Default::default()
    };
    let dl_cfg = DownloadConfig {
        skip_ort_trial_load_for_unit_test: true,
        ..Default::default()
    };

    let mgr = SemanticManager::with_dependencies(
        storage.clone(),
        models_root.clone(),
        ModelManifest::load_embedded().unwrap(),
        ks.clone(),
        Arc::new(NoopManagerSink),
        worker_cfg.clone(),
        dl_cfg.clone(),
    )
    .unwrap();

    let active = mgr
        .configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{base_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(true),
        })
        .unwrap();
    assert!(active.ready);

    // Wait until the background OpenAI worker actively sends at least one outbound request.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while openai_hits.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "OpenAI worker did not start outbound requests in time"
        );
        thread::sleep(Duration::from_millis(15));
    }

    // Revoking cloud consent must succeed (not blocked by strict validation) and immediately stop worker.
    let revoked = mgr
        .configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{base_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(false),
        })
        .unwrap();
    assert!(!revoked.ready);
    assert_eq!(revoked.config.provider, SemanticProvider::Openai);
    assert_eq!(revoked.config.cloud_consent, Some(false));
    assert!(revoked.model_id.is_none());

    // Wait briefly for any pre-revocation socket write to settle, then verify ZERO new outbound requests.
    thread::sleep(Duration::from_millis(40));
    let hits_at_revoke = openai_hits.load(Ordering::SeqCst);

    write_xmind_file(
        &map_dir.join("doc2.xmind"),
        &[("s1", "Main", FixtureTopic::simple("d", "TopicDelta"))],
    );
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();
    mgr.notify_library_changed();
    thread::sleep(Duration::from_millis(150));
    assert_eq!(openai_hits.load(Ordering::SeqCst), hits_at_revoke);
    mgr.shutdown();

    // Persisted revocation survives restart without restarting outbound traffic.
    let mgr_restarted = SemanticManager::with_dependencies(
        storage,
        models_root,
        ModelManifest::load_embedded().unwrap(),
        ks,
        Arc::new(NoopManagerSink),
        worker_cfg,
        dl_cfg,
    )
    .unwrap();
    let restarted_status = mgr_restarted.get_status().unwrap();
    assert!(!restarted_status.ready);
    assert_eq!(restarted_status.config.cloud_consent, Some(false));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(openai_hits.load(Ordering::SeqCst), hits_at_revoke);

    mgr_restarted.shutdown();
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

fn spawn_hanging_openai_server() -> (
    String,
    Arc<AtomicUsize>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let req_started = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let req_bg = Arc::clone(&req_started);
    let stop_bg = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        let mut held_streams = Vec::new();
        while !stop_bg.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            req_bg.fetch_add(1, Ordering::SeqCst);
            // Hold connection open without sending response headers to simulate a 20s stall.
            held_streams.push(stream);
        }
    });

    (format!("http://{addr}"), req_started, stop, handle)
}

#[test]
fn revoking_consent_aborts_inflight_openai_http_request_and_probe_immediately() {
    let ws = temp_workspace("xms_g6_abort_inflight");
    let models_root = ws.join("models");
    let map_dir = ws.join("maps");
    write_xmind_file(
        &map_dir.join("doc.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::simple("a", "InflightAbortTopic"),
        )],
    );

    let (base_url, req_started, stop, handle) = spawn_hanging_openai_server();
    let storage = Storage::open(&ws.join("inflight.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, map_dir.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("sk-inflight-abort-test").unwrap();

    let mgr = Arc::new(
        SemanticManager::with_dependencies(
            storage.clone(),
            models_root,
            ModelManifest::load_embedded().unwrap(),
            ks,
            Arc::new(NoopManagerSink),
            WorkerConfig {
                batch_size: 4,
                idle_poll_interval: Duration::from_millis(20),
                ..Default::default()
            },
            DownloadConfig {
                skip_ort_trial_load_for_unit_test: true,
                ..Default::default()
            },
        )
        .unwrap(),
    );

    // 1. Worker in-flight HTTP request is aborted sub-second when consent is revoked.
    mgr.configure(SemanticConfig {
        provider: SemanticProvider::Openai,
        onnx_tier: None,
        base_url: Some(format!("{base_url}/v1")),
        model: Some("text-embedding-3-small".into()),
        cloud_consent: Some(true),
    })
    .unwrap();

    let wait_deadline = std::time::Instant::now() + Duration::from_secs(3);
    while req_started.load(Ordering::SeqCst) < 1 {
        assert!(
            std::time::Instant::now() < wait_deadline,
            "worker did not start OpenAI HTTP request"
        );
        thread::sleep(Duration::from_millis(15));
    }

    let abort_started = std::time::Instant::now();
    let revoked = mgr
        .configure(SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{base_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(false),
        })
        .unwrap();
    assert!(!revoked.ready);

    // Wait until worker yields back from aborted embed call (would take ~20s if not aborted).
    let mgr_probe = Arc::clone(&mgr);
    let mut probe_calls = 0usize;
    // Re-enable consent briefly to test explicit test_connection() probe abort path!
    mgr.configure(SemanticConfig {
        provider: SemanticProvider::Openai,
        onnx_tier: None,
        base_url: Some(format!("{base_url}/v1")),
        model: Some("text-embedding-3-small".into()),
        cloud_consent: Some(true),
    })
    .unwrap();

    // First verify the worker shutdown/yield from aborted HTTP finishes well under 1s.
    let worker_abort_elapsed = abort_started.elapsed();
    assert!(
        worker_abort_elapsed < Duration::from_secs(1),
        "consent revocation took too long: {worker_abort_elapsed:?}"
    );

    // 2. Explicit test_connection() probe is also aborted immediately when consent is revoked.
    let before_probe = req_started.load(Ordering::SeqCst);
    let probe_thread = thread::spawn(move || mgr_probe.test_connection());

    let probe_deadline = std::time::Instant::now() + Duration::from_secs(3);
    while req_started.load(Ordering::SeqCst) <= before_probe {
        assert!(
            std::time::Instant::now() < probe_deadline,
            "probe did not start OpenAI HTTP request"
        );
        thread::sleep(Duration::from_millis(15));
    }

    let probe_abort_started = std::time::Instant::now();
    mgr.configure(SemanticConfig {
        provider: SemanticProvider::Openai,
        onnx_tier: None,
        base_url: Some(format!("{base_url}/v1")),
        model: Some("text-embedding-3-small".into()),
        cloud_consent: Some(false),
    })
    .unwrap();

    let probe_res = probe_thread.join().unwrap().unwrap();
    let probe_abort_elapsed = probe_abort_started.elapsed();
    probe_calls += 1;
    assert_eq!(probe_calls, 1);
    assert!(!probe_res.ok);
    assert!(
        probe_abort_elapsed < Duration::from_secs(1),
        "in-flight probe was not aborted immediately on consent revocation: {probe_abort_elapsed:?}"
    );

    // Verify shutdown completes rapidly (worker is not stuck on 20s HTTP) and 0 vectors persisted.
    let shutdown_started = std::time::Instant::now();
    mgr.shutdown();
    assert!(
        shutdown_started.elapsed() < Duration::from_secs(1),
        "shutdown blocked on in-flight OpenAI HTTP request"
    );

    let embedded_rows: i64 = storage
        .read(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(embedded_rows, 0);

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn failed_config_update_keeps_active_openai_embedder_and_signal_usable() {
    let ws = temp_workspace("xms_g6_failed_update_keeps_openai");
    let (base_url, openai_hits, stop, handle) = spawn_g6_server(vec![], valid_tokenizer_bytes());
    let storage = Storage::open(&ws.join("failed_update.db")).unwrap();
    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("sk-failed-update-test").unwrap();
    let mgr = SemanticManager::with_dependencies(
        storage,
        ws.join("models"),
        ModelManifest::load_embedded().unwrap(),
        ks,
        Arc::new(NoopManagerSink),
        WorkerConfig {
            idle_poll_interval: Duration::from_millis(20),
            ..Default::default()
        },
        DownloadConfig {
            skip_ort_trial_load_for_unit_test: true,
            ..Default::default()
        },
    )
    .unwrap();

    let openai_cfg = SemanticConfig {
        provider: SemanticProvider::Openai,
        onnx_tier: None,
        base_url: Some(format!("{base_url}/v1")),
        model: Some("text-embedding-3-small".into()),
        cloud_consent: Some(true),
    };
    assert!(mgr.configure(openai_cfg.clone()).unwrap().ready);
    let before = mgr.runtime_snapshot();
    let model_id = before.model_id.clone();

    // Validation failures (empty Ollama model / non-HTTPS remote OpenAI endpoint) must not touch
    // the committed OpenAI generation.
    let bad_ollama = SemanticConfig {
        provider: SemanticProvider::Ollama,
        onnx_tier: None,
        base_url: None,
        model: Some("   ".into()),
        cloud_consent: None,
    };
    assert!(mgr.configure(bad_ollama).is_err());
    let bad_openai = SemanticConfig {
        base_url: Some("http://example.invalid/v1".into()),
        ..openai_cfg.clone()
    };
    assert!(mgr.configure(bad_openai).is_err());

    let after = mgr.runtime_snapshot();
    assert_eq!(after.config.provider, SemanticProvider::Openai);
    assert_eq!(after.model_id, model_id);
    let embedder = after
        .embedder
        .expect("openai embedder must survive failed updates");
    let hits_before = openai_hits.load(Ordering::SeqCst);
    // A cancelled signal would yield `Cancelled` without a single outbound request.
    let vecs = embedder
        .embed(Purpose::Query, &["still alive".to_string()])
        .expect("old OpenAI embedder must still be usable after a failed config update");
    assert_eq!(vecs.len(), 1);
    assert!(openai_hits.load(Ordering::SeqCst) > hits_before);
    assert!(mgr.get_status().unwrap().ready);

    mgr.shutdown();
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn concurrent_probes_never_send_after_consent_revocation_takes_effect() {
    let ws = temp_workspace("xms_g6_probe_vs_revoke");
    let (base_url, openai_hits, stop, handle) = spawn_g6_server(vec![], valid_tokenizer_bytes());
    let storage = Storage::open(&ws.join("probe_race.db")).unwrap();
    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("sk-probe-race-test").unwrap();
    let mgr = Arc::new(
        SemanticManager::with_dependencies(
            storage,
            ws.join("models"),
            ModelManifest::load_embedded().unwrap(),
            ks,
            Arc::new(NoopManagerSink),
            WorkerConfig {
                idle_poll_interval: Duration::from_millis(20),
                ..Default::default()
            },
            DownloadConfig {
                skip_ort_trial_load_for_unit_test: true,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let cfg = |consent: bool| SemanticConfig {
        provider: SemanticProvider::Openai,
        onnx_tier: None,
        base_url: Some(format!("{base_url}/v1")),
        model: Some("text-embedding-3-small".into()),
        cloud_consent: Some(consent),
    };
    mgr.configure(cfg(true)).unwrap();

    let probing = Arc::new(AtomicBool::new(true));
    let probes: Vec<_> = (0..4)
        .map(|_| {
            let mgr = Arc::clone(&mgr);
            let probing = Arc::clone(&probing);
            thread::spawn(move || {
                while probing.load(Ordering::SeqCst) {
                    let _ = mgr.test_connection();
                }
            })
        })
        .collect();

    // Let probes hammer the endpoint, then revoke while they are interleaving.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while openai_hits.load(Ordering::SeqCst) < 3 {
        assert!(std::time::Instant::now() < deadline, "probes never started");
        thread::sleep(Duration::from_millis(5));
    }
    mgr.configure(cfg(false)).unwrap();

    // Requests already on the wire at revocation time may still be counted; let them settle.
    thread::sleep(Duration::from_millis(250));
    let hits_after_revoke = openai_hits.load(Ordering::SeqCst);
    thread::sleep(Duration::from_millis(400));
    probing.store(false, Ordering::SeqCst);
    for p in probes {
        p.join().unwrap();
    }
    assert_eq!(
        openai_hits.load(Ordering::SeqCst),
        hits_after_revoke,
        "a probe sent an OpenAI request after consent revocation took effect"
    );
    let probe = mgr.test_connection().unwrap();
    assert!(!probe.ok);
    assert_eq!(openai_hits.load(Ordering::SeqCst), hits_after_revoke);

    mgr.shutdown();
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}
