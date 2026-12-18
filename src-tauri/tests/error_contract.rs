use xmapseek_lib::app_info_payload;
use xmapseek_lib::commands::system::validate_settings;
use xmapseek_lib::dto::{Settings, IPC_VERSION};
use xmapseek_lib::error::{sanitize_message, AppError, ErrorCode};
use xmapseek_lib::storage::Storage;

#[test]
fn error_codes_retryable_mapping_matches_spec() {
    assert_eq!(ErrorCode::ALL.len(), 24);
    for code in ErrorCode::ALL {
        let err = AppError::new(code, "example failure");
        let expected_retryable = matches!(
            code,
            ErrorCode::Busy
                | ErrorCode::Timeout
                | ErrorCode::IoError
                | ErrorCode::ProviderError
                | ErrorCode::ModelDownloadFailed
        );
        assert_eq!(err.retryable, expected_retryable, "code={code}");
    }
}

#[test]
fn sanitize_message_redacts_secrets_and_control_chars() {
    let s1 = sanitize_message("Auth failed with sk-secret123456\nmore details");
    assert!(!s1.contains("sk-secret123456"));
    assert!(s1.contains("[REDACTED]"));
    assert!(!s1.contains('\n'));

    let s2 = sanitize_message("Bearer super-secret-token");
    assert!(!s2.contains("super-secret-token"));
    assert!(s2.contains("[REDACTED]"));

    let s3 = sanitize_message("   \n\t  ");
    assert_eq!(s3, "Operation failed");

    let long_input = "a".repeat(500);
    let s4 = sanitize_message(&long_input);
    assert!(s4.len() <= 240);
    assert!(s4.ends_with("..."));
}

#[test]
fn handshake_and_settings_idempotence() {
    let info = app_info_payload();
    assert_eq!(info.ipc_version, IPC_VERSION);
    assert!(!info.app_version.is_empty());

    let storage = Storage::open_in_memory().unwrap();
    let defaults = storage.get_settings().unwrap();
    assert_eq!(defaults, Settings::default());

    let custom = Settings {
        shortcut: "Ctrl+Shift+K".to_string(),
        locate_enabled: true,
    };
    storage.update_settings(&custom).unwrap();
    storage.update_settings(&custom).unwrap();
    assert_eq!(storage.get_settings().unwrap(), custom);

    let bad = Settings {
        shortcut: "   ".to_string(),
        locate_enabled: false,
    };
    let err = validate_settings(&bad).unwrap_err();
    assert_eq!(err.code, ErrorCode::InvalidArgument);
    assert_eq!(err.field.as_deref(), Some("shortcut"));
}
