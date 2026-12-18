use serde::{Deserialize, Serialize};
use std::fmt;

/// Fixed error codes defined by `xms.ipc 1.0.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    VersionMismatch,
    InvalidArgument,
    NotFound,
    OutOfScope,
    DirectoryOverlap,
    UnsupportedFormat,
    ArchiveLimit,
    ParseFailed,
    StaleFile,
    Cancelled,
    Busy,
    Offline,
    IoError,
    DiskFull,
    Timeout,
    HotkeyConflict,
    KeychainUnavailable,
    ConsentRequired,
    ModelInvalid,
    ModelDownloadFailed,
    ProviderError,
    ClipboardError,
    OpenFailed,
    Internal,
}

impl ErrorCode {
    pub const ALL: [ErrorCode; 24] = [
        Self::VersionMismatch,
        Self::InvalidArgument,
        Self::NotFound,
        Self::OutOfScope,
        Self::DirectoryOverlap,
        Self::UnsupportedFormat,
        Self::ArchiveLimit,
        Self::ParseFailed,
        Self::StaleFile,
        Self::Cancelled,
        Self::Busy,
        Self::Offline,
        Self::IoError,
        Self::DiskFull,
        Self::Timeout,
        Self::HotkeyConflict,
        Self::KeychainUnavailable,
        Self::ConsentRequired,
        Self::ModelInvalid,
        Self::ModelDownloadFailed,
        Self::ProviderError,
        Self::ClipboardError,
        Self::OpenFailed,
        Self::Internal,
    ];

    /// Retryability policy frozen by `design.md §3.5`.
    pub const fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::Busy
                | Self::Timeout
                | Self::IoError
                | Self::ProviderError
                | Self::ModelDownloadFailed
        )
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VersionMismatch => "VERSION_MISMATCH",
            Self::InvalidArgument => "INVALID_ARGUMENT",
            Self::NotFound => "NOT_FOUND",
            Self::OutOfScope => "OUT_OF_SCOPE",
            Self::DirectoryOverlap => "DIRECTORY_OVERLAP",
            Self::UnsupportedFormat => "UNSUPPORTED_FORMAT",
            Self::ArchiveLimit => "ARCHIVE_LIMIT",
            Self::ParseFailed => "PARSE_FAILED",
            Self::StaleFile => "STALE_FILE",
            Self::Cancelled => "CANCELLED",
            Self::Busy => "BUSY",
            Self::Offline => "OFFLINE",
            Self::IoError => "IO_ERROR",
            Self::DiskFull => "DISK_FULL",
            Self::Timeout => "TIMEOUT",
            Self::HotkeyConflict => "HOTKEY_CONFLICT",
            Self::KeychainUnavailable => "KEYCHAIN_UNAVAILABLE",
            Self::ConsentRequired => "CONSENT_REQUIRED",
            Self::ModelInvalid => "MODEL_INVALID",
            Self::ModelDownloadFailed => "MODEL_DOWNLOAD_FAILED",
            Self::ProviderError => "PROVIDER_ERROR",
            Self::ClipboardError => "CLIPBOARD_ERROR",
            Self::OpenFailed => "OPEN_FAILED",
            Self::Internal => "INTERNAL",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Sanitized error payload returned across IPC commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: sanitize_message(&message.into()),
            retryable: code.is_retryable(),
            field: None,
        }
    }

    pub fn with_field(
        code: ErrorCode,
        field: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: sanitize_message(&message.into()),
            retryable: code.is_retryable(),
            field: Some(field.into()),
        }
    }

    pub fn invalid_argument(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::with_field(ErrorCode::InvalidArgument, field, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }
}

/// Strips control characters, potential credential patterns, and overly long content.
pub fn sanitize_message(raw: &str) -> String {
    const MAX_LEN: usize = 240;
    let cleaned: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let mut redacted = cleaned.trim().to_string();

    for marker in [
        "sk-",
        "Bearer ",
        "bearer ",
        "api_key=",
        "apikey=",
        "token=",
        "password=",
    ] {
        if let Some(idx) = redacted.find(marker) {
            let prefix = redacted[..idx].trim_end();
            redacted = if prefix.is_empty() {
                "[REDACTED]".to_string()
            } else {
                format!("{prefix} [REDACTED]")
            };
        }
    }

    if redacted.chars().count() > MAX_LEN {
        let truncated: String = redacted.chars().take(MAX_LEN - 3).collect();
        format!("{truncated}...")
    } else if redacted.is_empty() {
        "Operation failed".to_string()
    } else {
        redacted
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        match &err {
            rusqlite::Error::SqliteFailure(sqlite_err, _) => match sqlite_err.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    AppError::new(ErrorCode::Busy, "Database is busy")
                }
                rusqlite::ErrorCode::DiskFull => {
                    AppError::new(ErrorCode::DiskFull, "Database disk is full")
                }
                _ => AppError::new(
                    ErrorCode::Internal,
                    format!("Database error ({:?})", sqlite_err.code),
                ),
            },
            rusqlite::Error::QueryReturnedNoRows => AppError::not_found("Record not found"),
            _ => AppError::new(ErrorCode::Internal, "Database operation failed"),
        }
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        use std::io::ErrorKind;
        match err.kind() {
            ErrorKind::NotFound => AppError::new(ErrorCode::NotFound, "Resource not found"),
            ErrorKind::TimedOut => AppError::new(ErrorCode::Timeout, "I/O operation timed out"),
            _ => {
                // Windows ERROR_DISK_FULL (112) / POSIX ENOSPC (28)
                if matches!(err.raw_os_error(), Some(112) | Some(28)) {
                    AppError::new(ErrorCode::DiskFull, "Insufficient disk space")
                } else {
                    AppError::new(ErrorCode::IoError, format!("I/O error ({})", err.kind()))
                }
            }
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(_err: serde_json::Error) -> Self {
        AppError::new(ErrorCode::ParseFailed, "JSON deserialization failed")
    }
}
