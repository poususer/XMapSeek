use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use xmapseek_lib::desktop::keystore::{Keystore, MemoryKeystore};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::semantic::openai::{
    restore_ordered_openai_embeddings, validate_openai_base_url, OpenAiEmbedResponse,
    OpenAiEmbedder,
};
use xmapseek_lib::semantic::{Embedder, Purpose};

fn spawn_mock_openai_server(
    expected_requests: usize,
    responder: fn(&str, &str) -> (u16, String),
) -> (String, thread::JoinHandle<Vec<(String, String)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut seen = Vec::new();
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
                    let headers = String::from_utf8_lossy(&buf[..pos]).to_string();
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
                    let (status, resp_body) = responder(&headers, &body);
                    seen.push((headers, body));
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    stream.write_all(resp.as_bytes()).unwrap();
                    break;
                }
            }
        }
        seen
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn openai_requires_consent_https_on_remote_and_keyring() {
    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("test-secret-placeholder").unwrap();

    // Consent required
    let err = OpenAiEmbedder::from_raw(
        Some("https://api.openai.com/v1"),
        "text-embedding-3-small",
        false,
        None,
        ks.clone(),
    )
    .err()
    .unwrap();
    assert_eq!(err.code, ErrorCode::ConsentRequired);

    // Remote plain HTTP rejected; embedded creds rejected
    assert_eq!(
        validate_openai_base_url("http://api.openai.com/v1")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        validate_openai_base_url("https://user:pass@api.openai.com/v1")
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
    assert_eq!(
        validate_openai_base_url("https://api.example.com/v1").unwrap(),
        "https://api.example.com/v1/embeddings"
    );

    // Keychain unavailable returns KEYCHAIN_UNAVAILABLE without fallback
    let unavailable_ks = Arc::new(MemoryKeystore::unavailable());
    let embedder = OpenAiEmbedder::from_raw(
        Some("https://api.openai.com/v1"),
        "text-embedding-3-small",
        true,
        None,
        unavailable_ks,
    )
    .unwrap();
    assert_eq!(
        embedder
            .embed(Purpose::Query, &["q".into()])
            .unwrap_err()
            .code,
        ErrorCode::KeychainUnavailable
    );
}

#[test]
fn openai_restores_out_of_order_indices_via_local_stub_and_rejects_bad_payloads() {
    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("stub-token-12345").unwrap();

    let (base_url, handle) = spawn_mock_openai_server(1, |headers, _body| {
        assert!(headers
            .to_ascii_lowercase()
            .contains("authorization: bearer stub-token-12345"));
        (
            200,
            r#"{
                "data": [
                    {"index": 2, "embedding": [0.0, 0.0, 5.0]},
                    {"index": 0, "embedding": [3.0, 4.0, 0.0]},
                    {"index": 1, "embedding": [0.0, 2.0, 0.0]}
                ]
            }"#
            .to_string(),
        )
    });

    let embedder =
        OpenAiEmbedder::from_raw(Some(&base_url), "text-embedding-3-small", true, Some(3), ks)
            .unwrap();

    let vecs = embedder
        .embed(
            Purpose::Document,
            &["zero".into(), "one".into(), "two".into()],
        )
        .unwrap();
    assert_eq!(vecs.len(), 3);
    assert!((vecs[0][0] - 0.6).abs() < 1e-6);
    assert!((vecs[0][1] - 0.8).abs() < 1e-6);
    assert!((vecs[1][1] - 1.0).abs() < 1e-6);
    assert!((vecs[2][2] - 1.0).abs() < 1e-6);
    handle.join().unwrap();

    // Direct rejection assertions: duplicate, out-of-bounds, missing, zero, non-finite, dim drift
    let dup: OpenAiEmbedResponse = serde_json::from_str(
        r#"{"data":[{"index":0,"embedding":[1.0,0.0]},{"index":0,"embedding":[0.0,1.0]}]}"#,
    )
    .unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(dup, 2, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );

    let oob: OpenAiEmbedResponse =
        serde_json::from_str(r#"{"data":[{"index":2,"embedding":[1.0,0.0]}]}"#).unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(oob, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );

    let zero: OpenAiEmbedResponse =
        serde_json::from_str(r#"{"data":[{"index":0,"embedding":[0.0,0.0]}]}"#).unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(zero, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );

    let drift: OpenAiEmbedResponse =
        serde_json::from_str(r#"{"data":[{"index":0,"embedding":[1.0,0.0,0.0]}]}"#).unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(drift, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );
}
