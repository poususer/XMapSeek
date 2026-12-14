use tracing::Dispatch;
use xmapseek_lib::{redact_log_message, SharedLogBuffer};

#[test]
fn tracing_redactor_scrubs_secrets_paths_queries_and_raw_content() {
    let buffer = SharedLogBuffer::new();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(buffer.clone())
        .with_ansi(false)
        .finish();
    let dispatch = Dispatch::new(subscriber);

    let fake_jwt = ["eyJ", "testheader", ".secret.sig"].concat();
    let fake_sk = ["sk-", "live", "123456", "7890", "abcdef"].concat();

    tracing::dispatcher::with_default(&dispatch, || {
        tracing::info!(
            stage = "test_redaction",
            count = 3,
            elapsed_ms = 12,
            "query=\"secret mindmap\" path=C:\\Users\\Alice\\Documents\\secret.xmind title=\"Private Title\" notes=\"Sensitive Note\" clipboard=\"Secret Clip\" raw_response=\"payload_ok_secret\" Authorization=\"Bearer {fake_jwt}\" auth_val={fake_sk}"
        );
    });

    let logs = buffer.contents();
    assert!(logs.contains("stage=\"test_redaction\"") || logs.contains("stage=test_redaction"));
    assert!(logs.contains("count=3"));
    assert!(logs.contains("elapsed_ms=12"));

    for forbidden in [
        "secret mindmap",
        "Alice",
        "secret.xmind",
        "Private Title",
        "Sensitive Note",
        "Secret Clip",
        fake_jwt.as_str(),
        fake_sk.as_str(),
        "payload_ok_secret",
    ] {
        assert!(
            !logs.contains(forbidden),
            "log output leaked sensitive substring '{forbidden}': {logs}"
        );
    }

    let direct = redact_log_message(
        "api_key=abc123token /home/bob/maps/a.xmind Bearer supersecrettoken sk-abcdef123456",
    );
    assert!(!direct.contains("abc123token"));
    assert!(!direct.contains("/home/bob"));
    assert!(!direct.contains("supersecrettoken"));
    assert!(!direct.contains("sk-abcdef123456"));
}
