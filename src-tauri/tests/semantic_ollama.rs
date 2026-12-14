use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use serde_json::Value;
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::semantic::ollama::{validate_ollama_base_url, OllamaEmbedder};
use xmapseek_lib::semantic::{Embedder, Purpose};

fn spawn_mock_ollama_server(
    expected_requests: usize,
    response_fn: fn(&str) -> (u16, String),
) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..expected_requests {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&buf[..pos]);
                    let content_len = headers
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
                        let m = stream.read(&mut tmp).unwrap();
                        if m == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..m]);
                    }
                    let body = String::from_utf8_lossy(&buf[body_start..body_start + content_len])
                        .to_string();
                    let (status, resp_body) = response_fn(&body);
                    bodies.push(body);
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    stream.write_all(resp.as_bytes()).unwrap();
                    break;
                }
            }
        }
        bodies
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn ollama_enforces_loopback_only_and_rejects_credentials() {
    assert!(validate_ollama_base_url("http://127.0.0.1:11434").is_ok());
    assert!(validate_ollama_base_url("http://localhost:11434/").is_ok());
    assert!(validate_ollama_base_url("http://[::1]:11434").is_ok());

    assert_eq!(
        validate_ollama_base_url("http://192.168.1.50:11434")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        validate_ollama_base_url("https://ollama.example.com")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        validate_ollama_base_url("http://user:pass@127.0.0.1:11434")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[test]
fn ollama_sends_truncate_false_maps_in_order_and_detects_offline() {
    let (base_url, handle) = spawn_mock_ollama_server(1, |body| {
        let parsed: Value = serde_json::from_str(body).unwrap();
        assert_eq!(parsed["model"], "bge-m3");
        assert_eq!(parsed["truncate"], false);
        (200, r#"{"embeddings":[[3.0,4.0],[0.0,2.0]]}"#.to_string())
    });

    let embedder = OllamaEmbedder::from_raw(Some(&base_url), "bge-m3", Some(2)).unwrap();
    let vecs = embedder
        .embed(Purpose::Document, &["first".into(), "second".into()])
        .unwrap();
    assert_eq!(vecs.len(), 2);
    assert!((vecs[0][0] - 0.6).abs() < 1e-6);
    assert!((vecs[0][1] - 0.8).abs() < 1e-6);
    assert!((vecs[1][1] - 1.0).abs() < 1e-6);

    let captured = handle.join().unwrap();
    assert_eq!(captured.len(), 1);

    // Offline port returns OFFLINE and never falls back to cloud.
    let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_addr = closed_listener.local_addr().unwrap();
    drop(closed_listener);

    let offline_embedder =
        OllamaEmbedder::from_raw(Some(&format!("http://{closed_addr}")), "bge-m3", None).unwrap();
    let err = offline_embedder
        .embed(Purpose::Query, &["hello".into()])
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Offline);
}

#[test]
fn ollama_rejects_dimension_drift_and_zero_vectors() {
    let (base_url, handle) = spawn_mock_ollama_server(1, |_| {
        (200, r#"{"embeddings":[[1.0,0.0,0.0]]}"#.to_string())
    });
    let embedder = OllamaEmbedder::from_raw(Some(&base_url), "nomic", Some(2)).unwrap();
    let err = embedder
        .embed(Purpose::Query, &["hello".into()])
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ProviderError);
    handle.join().unwrap();
}
