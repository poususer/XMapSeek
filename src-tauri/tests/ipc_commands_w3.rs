mod fixtures;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::search::search_with_semantic_impl;
use xmapseek_lib::commands::semantic::{
    cancel_model_download_impl, clear_api_key_impl, configure_semantic_impl, download_model_impl,
    get_semantic_status_impl, set_api_key_impl, test_semantic_connection_impl,
};
use xmapseek_lib::desktop::keystore::MemoryKeystore;
use xmapseek_lib::dto::{
    ModelDownloadSource, ModelPackageState, ModelTier, SearchMode, SearchRequest, SemanticConfig,
    SemanticProvider,
};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::semantic::download::{sha256_hex, DownloadConfig};
use xmapseek_lib::semantic::manager::{NoopManagerSink, SemanticManager};
use xmapseek_lib::semantic::manifest::{
    ManifestModelSpec, MirrorUrls, ModelFileSpec, ModelManifest,
};
use xmapseek_lib::semantic::worker::WorkerConfig;
use xmapseek_lib::semantic::PoolingKind;
use xmapseek_lib::storage::Storage;

fn spawn_local_semantic_hub(
    onnx_bytes: Vec<u8>,
    tok_bytes: Vec<u8>,
) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut body_str = String::new();
            let mut header_str = String::new();
            loop {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_str = String::from_utf8_lossy(&buf[..pos]).to_string();
                    let content_len = header_str
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            if k.eq_ignore_ascii_case("content-length") {
                                v.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    let body_start = pos + 4;
                    while buf.len() < body_start + content_len {
                        let m = stream.read(&mut tmp).unwrap_or(0);
                        if m == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..m]);
                    }
                    let end = (body_start + content_len).min(buf.len());
                    body_str = String::from_utf8_lossy(&buf[body_start..end]).to_string();
                    break;
                }
            }
            if header_str.is_empty() {
                continue;
            }
            let first = header_str.lines().next().unwrap_or("");
            let path = first.split_whitespace().nth(1).unwrap_or("/");
            let input_count = serde_json::from_str::<serde_json::Value>(&body_str)
                .ok()
                .and_then(|v| v.get("input")?.as_array().map(|a| a.len()))
                .unwrap_or(1);

            if path == "/model.onnx" {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    onnx_bytes.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&onnx_bytes);
            } else if path == "/tokenizer.json" {
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    tok_bytes.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&tok_bytes);
            } else if path == "/api/embed" {
                let vecs: Vec<[f32; 3]> = vec![[1.0, 0.0, 0.0]; input_count];
                let body = serde_json::json!({ "embeddings": vecs }).to_string();
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
            } else {
                let data: Vec<serde_json::Value> = (0..input_count)
                    .map(|idx| serde_json::json!({"index": idx, "embedding": [0.0, 1.0, 0.0]}))
                    .collect();
                let body = serde_json::json!({ "data": data }).to_string();
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
            }
        }
    });

    (format!("http://{addr}"), stop, handle)
}

#[test]
fn w3_semantic_commands_configure_keystore_download_and_search_wire() {
    let ws = temp_workspace("xms_cmd_w3");
    let map_dir = ws.join("maps");
    write_xmind_file(
        &map_dir.join("demo.xmind"),
        &[(
            "s1",
            "Main",
            FixtureTopic::with_children(
                "root",
                "工作流",
                "说明",
                vec![],
                vec![FixtureTopic::simple("c1", "知识图谱")],
            ),
        )],
    );

    let onnx_bytes = vec![0x11u8; 4096];
    let tok_bytes = br#"{"version":"1.0","truncation":null,"padding":null,"added_tokens":[{"id":0,"content":"[UNK]","single_word":false,"lstrip":false,"rstrip":false,"normalized":false,"special":true}],"normalizer":null,"pre_tokenizer":{"type":"Whitespace"},"post_processor":null,"decoder":null,"model":{"type":"WordLevel","unk_token":"[UNK]","vocab":{"[UNK]":0}}}"#.to_vec();
    let (hub_url, stop, handle) = spawn_local_semantic_hub(onnx_bytes.clone(), tok_bytes.clone());

    let manifest = ModelManifest {
        manifest_version: 1,
        signature_alg: "sha256-canonical-v1".into(),
        models: vec![ManifestModelSpec {
            tier: ModelTier::Fast,
            name: "cmd-fast".into(),
            repo_id: "test/cmd-fast".into(),
            revision: "r1".into(),
            display_name: "Cmd Fast".into(),
            dim: 3,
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
                        huggingface: format!("{hub_url}/model.onnx"),
                        hf_mirror: format!("{hub_url}/model.onnx"),
                        modelscope: format!("{hub_url}/model.onnx"),
                    },
                },
                ModelFileSpec {
                    local_name: "tokenizer.json".into(),
                    size: tok_bytes.len() as u64,
                    sha256: sha256_hex(&tok_bytes),
                    mirrors: MirrorUrls {
                        huggingface: format!("{hub_url}/tokenizer.json"),
                        hf_mirror: format!("{hub_url}/tokenizer.json"),
                        modelscope: format!("{hub_url}/tokenizer.json"),
                    },
                },
            ],
        }],
    };

    let storage = Storage::open(&ws.join("w3.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, map_dir.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let keystore = Arc::new(MemoryKeystore::new());
    let mgr = SemanticManager::with_dependencies(
        storage.clone(),
        ws.join("models"),
        manifest,
        keystore,
        Arc::new(NoopManagerSink),
        WorkerConfig {
            idle_poll_interval: Duration::from_secs(30),
            ..Default::default()
        },
        DownloadConfig {
            retry_backoffs: vec![Duration::from_millis(10)],
            skip_ort_trial_load_for_unit_test: true,
            ..Default::default()
        },
    )
    .unwrap();

    let init_status = get_semantic_status_impl(&mgr).unwrap();
    assert_eq!(init_status.config.provider, SemanticProvider::Off);
    assert!(!init_status.ready);
    assert!(!init_status.has_api_key);

    // Download fast model via command impl
    download_model_impl(&mgr, ModelTier::Fast, ModelDownloadSource::Auto).unwrap();
    let after_dl = get_semantic_status_impl(&mgr).unwrap();
    assert_eq!(after_dl.packages[0].state, ModelPackageState::Installed);
    cancel_model_download_impl(&mgr).unwrap();

    // OpenAI without consent -> CONSENT_REQUIRED
    let err = configure_semantic_impl(
        &mgr,
        SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{hub_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(false),
        },
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ConsentRequired);

    // API key write-only, never echoed in status or DB
    let secret_marker = "xms-test-secret-never-echo";
    set_api_key_impl(&mgr, secret_marker.into()).unwrap();
    let st_openai = configure_semantic_impl(
        &mgr,
        SemanticConfig {
            provider: SemanticProvider::Openai,
            onnx_tier: None,
            base_url: Some(format!("{hub_url}/v1")),
            model: Some("text-embedding-3-small".into()),
            cloud_consent: Some(true),
        },
    )
    .unwrap();
    assert!(st_openai.ready);
    assert!(st_openai.has_api_key);
    assert!(!serde_json::to_string(&st_openai)
        .unwrap()
        .contains(secret_marker));
    let conn_test = test_semantic_connection_impl(&mgr).unwrap();
    assert!(conn_test.ok);
    assert_eq!(conn_test.dim, Some(3));

    clear_api_key_impl(&mgr).unwrap();
    assert!(!get_semantic_status_impl(&mgr).unwrap().has_api_key);

    // Switch to Ollama local loopback and verify connection + hybrid search
    let st_ollama = configure_semantic_impl(
        &mgr,
        SemanticConfig {
            provider: SemanticProvider::Ollama,
            onnx_tier: None,
            base_url: Some(hub_url.clone()),
            model: Some("nomic-embed-text".into()),
            cloud_consent: None,
        },
    )
    .unwrap();
    assert!(st_ollama.ready);
    let ollama_conn = test_semantic_connection_impl(&mgr).unwrap();
    assert!(ollama_conn.ok);
    assert_eq!(ollama_conn.dim, Some(3));

    mgr.worker().drain_sync();
    let cancel = SearchCancellation::new();
    let resp = search_with_semantic_impl(
        &storage,
        &cancel,
        &mgr,
        SearchRequest {
            query: "知识".into(),
            mode: SearchMode::Hybrid,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: Some("q1".into()),
        },
    )
    .unwrap();
    assert_eq!(resp.total, 2);
    assert_eq!(resp.hits[0].topic_id, "c1");
    assert_eq!(resp.coverage.vector_ready, 2);
    assert_eq!(resp.coverage.eligible, 2);

    // Off disables semantic immediately
    let st_off = configure_semantic_impl(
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
    assert!(!st_off.ready);

    mgr.shutdown();
    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}
