mod fixtures;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use fixtures::temp_workspace;
use xmapseek_lib::dto::{
    ModelDownloadProgressEvent, ModelDownloadSource, ModelDownloadState, ModelPackageState,
    ModelTier,
};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::semantic::download::{
    download_and_install_model, sha256_hex, DownloadConfig, DownloadProgressSink,
};
use xmapseek_lib::semantic::manifest::{
    inspect_package_status, installed_model_dir, staging_model_dir, ManifestModelSpec, MirrorUrls,
    ModelFileSpec,
};
use xmapseek_lib::semantic::PoolingKind;

#[derive(Default)]
struct CaptureProgress {
    events: Mutex<Vec<ModelDownloadProgressEvent>>,
}

impl DownloadProgressSink for CaptureProgress {
    fn on_progress(&self, event: ModelDownloadProgressEvent) {
        self.events.lock().unwrap().push(event);
    }
}

fn minimal_valid_tokenizer_bytes() -> Vec<u8> {
    br#"{
  "version": "1.0",
  "truncation": null,
  "padding": null,
  "added_tokens": [{"id": 0, "content": "[UNK]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}],
  "normalizer": {"type": "Lowercase"},
  "pre_tokenizer": {"type": "Whitespace"},
  "post_processor": null,
  "decoder": null,
  "model": {
    "type": "WordLevel",
    "unk_token": "[UNK]",
    "vocab": {"[UNK]": 0, "hello": 1}
  }
}"#
    .to_vec()
}

fn spawn_range_server(
    onnx_payload: Vec<u8>,
    tok_payload: Vec<u8>,
    etag: &'static str,
    retry_429_once: bool,
    force_200_instead_of_206: bool,
) -> (
    String,
    Arc<AtomicUsize>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let range_hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let range_hits_bg = Arc::clone(&range_hits);
    let stop_bg = Arc::clone(&stop);
    let mut sent_429 = !retry_429_once;

    let handle = thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            let Ok((mut stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let mut req_buf = [0u8; 4096];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            if n == 0 {
                continue;
            }
            let req_text = String::from_utf8_lossy(&req_buf[..n]);
            let first_line = req_text.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");

            if path == "/fail" {
                let _ = stream.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }

            if !sent_429 && path == "/model.onnx" {
                sent_429 = true;
                let _ = stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            }

            let data: &[u8] = if path == "/tokenizer.json" {
                &tok_payload
            } else {
                &onnx_payload
            };

            let range_start = req_text.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                if k.eq_ignore_ascii_case("range") {
                    let rest = v.trim().strip_prefix("bytes=")?;
                    let (s, _) = rest.split_once('-')?;
                    s.parse::<usize>().ok()
                } else {
                    None
                }
            });

            let if_range = req_text.lines().find_map(|line| {
                let (k, v) = line.split_once(':')?;
                if k.eq_ignore_ascii_case("if-range") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            });

            if let Some(start) = range_start {
                let etag_ok = if_range.as_deref().is_none_or(|ir| ir == etag);
                if !force_200_instead_of_206 && etag_ok && start < data.len() {
                    range_hits_bg.fetch_add(1, Ordering::SeqCst);
                    let slice = &data[start..];
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\nETag: {etag}\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len() - 1,
                        data.len(),
                        slice.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(slice);
                    continue;
                }
            }

            let header = format!(
                "HTTP/1.1 200 OK\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(data);
        }
    });

    (format!("http://{addr}"), range_hits, stop, handle)
}

fn make_spec(
    base_url: &str,
    onnx_bytes: &[u8],
    tok_bytes: &[u8],
    bad_sha: bool,
) -> ManifestModelSpec {
    let onnx_sha = if bad_sha {
        "0".repeat(64)
    } else {
        sha256_hex(onnx_bytes)
    };
    ManifestModelSpec {
        tier: ModelTier::Fast,
        name: "test-model".into(),
        repo_id: "test/model".into(),
        revision: "rev123".into(),
        display_name: "Test Model".into(),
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
                sha256: onnx_sha,
                mirrors: MirrorUrls {
                    huggingface: format!("{base_url}/fail"),
                    hf_mirror: format!("{base_url}/model.onnx"),
                    modelscope: format!("{base_url}/model.onnx"),
                },
            },
            ModelFileSpec {
                local_name: "tokenizer.json".into(),
                size: tok_bytes.len() as u64,
                sha256: sha256_hex(tok_bytes),
                mirrors: MirrorUrls {
                    huggingface: format!("{base_url}/fail"),
                    hf_mirror: format!("{base_url}/tokenizer.json"),
                    modelscope: format!("{base_url}/tokenizer.json"),
                },
            },
        ],
    }
}

#[test]
fn download_resumes_with_range_if_range_falls_back_mirrors_and_publishes_atomically() {
    let ws = temp_workspace("xms_dl_resume");
    let models_root = ws.join("models");
    let onnx_bytes = vec![0x42u8; 64 * 1024];
    let tok_bytes = minimal_valid_tokenizer_bytes();

    let (base_url, range_hits, stop, handle) = spawn_range_server(
        onnx_bytes.clone(),
        tok_bytes.clone(),
        "\"etag-v1\"",
        true,
        false,
    );
    let spec = make_spec(&base_url, &onnx_bytes, &tok_bytes, false);

    // Seed an interrupted `.part` file + `.part.meta` with matching strong ETag.
    let staging_dir = staging_model_dir(&models_root, ModelTier::Fast);
    std::fs::create_dir_all(&staging_dir).unwrap();
    let prefix_len = 24 * 1024;
    std::fs::write(
        staging_dir.join("model.onnx.part"),
        &onnx_bytes[..prefix_len],
    )
    .unwrap();
    std::fs::write(
        staging_dir.join("model.onnx.part.meta"),
        r#"{"etag":"\"etag-v1\""}"#,
    )
    .unwrap();
    assert_eq!(
        inspect_package_status(&models_root, &spec).state,
        ModelPackageState::Partial
    );

    let cfg = DownloadConfig {
        connect_timeout: Duration::from_secs(2),
        stall_timeout: Duration::from_secs(5),
        retry_backoffs: vec![Duration::from_millis(10)],
        skip_ort_trial_load_for_unit_test: true,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = CaptureProgress::default();

    let outcome = download_and_install_model(
        &models_root,
        &spec,
        ModelDownloadSource::Auto,
        &cfg,
        &cancel,
        &sink,
    )
    .unwrap();

    assert_eq!(outcome.source_used, ModelDownloadSource::HfMirror);
    assert_eq!(outcome.resumed_bytes, prefix_len as u64);
    assert_eq!(range_hits.load(Ordering::SeqCst), 1);

    let status = inspect_package_status(&models_root, &spec);
    assert_eq!(status.state, ModelPackageState::Installed);
    assert_eq!(
        std::fs::read(installed_model_dir(&models_root, ModelTier::Fast).join("model.onnx"))
            .unwrap(),
        onnx_bytes
    );
    {
        let events = sink.events.lock().unwrap();
        assert!(events
            .iter()
            .any(|e| e.state == ModelDownloadState::Verifying));
        assert!(events.iter().any(|e| e.state == ModelDownloadState::Done));
    }

    // Attempt a bad SHA-256 download -> must fail and preserve previously installed package!
    let bad_spec = make_spec(&base_url, &onnx_bytes, &tok_bytes, true);
    let err = download_and_install_model(
        &models_root,
        &bad_spec,
        ModelDownloadSource::HfMirror,
        &cfg,
        &cancel,
        &sink,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::ModelInvalid);
    assert_eq!(
        inspect_package_status(&models_root, &spec).state,
        ModelPackageState::Installed
    );

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn download_restarts_from_zero_when_etag_changes_or_server_returns_200() {
    let ws = temp_workspace("xms_dl_200");
    let models_root = ws.join("models");
    let onnx_bytes = vec![0x55u8; 32 * 1024];
    let tok_bytes = minimal_valid_tokenizer_bytes();

    // Server returns 200 instead of 206 -> downloader must truncate and write clean bytes.
    let (base_url, range_hits, stop, handle) = spawn_range_server(
        onnx_bytes.clone(),
        tok_bytes.clone(),
        "\"etag-v2\"",
        false,
        true,
    );
    let spec = make_spec(&base_url, &onnx_bytes, &tok_bytes, false);

    let staging_dir = staging_model_dir(&models_root, ModelTier::Fast);
    std::fs::create_dir_all(&staging_dir).unwrap();
    std::fs::write(staging_dir.join("model.onnx.part"), vec![0xFFu8; 10_000]).unwrap();
    std::fs::write(
        staging_dir.join("model.onnx.part.meta"),
        r#"{"etag":"\"etag-old\""}"#,
    )
    .unwrap();

    let cfg = DownloadConfig {
        connect_timeout: Duration::from_secs(2),
        stall_timeout: Duration::from_secs(5),
        retry_backoffs: vec![Duration::from_millis(10)],
        skip_ort_trial_load_for_unit_test: true,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = CaptureProgress::default();

    let outcome = download_and_install_model(
        &models_root,
        &spec,
        ModelDownloadSource::Modelscope,
        &cfg,
        &cancel,
        &sink,
    )
    .unwrap();

    assert_eq!(outcome.resumed_bytes, 0);
    assert_eq!(range_hits.load(Ordering::SeqCst), 0);
    assert_eq!(
        inspect_package_status(&models_root, &spec).state,
        ModelPackageState::Installed
    );

    stop.store(true, Ordering::SeqCst);
    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}
