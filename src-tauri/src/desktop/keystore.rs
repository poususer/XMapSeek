use std::sync::{Arc, RwLock};

use zeroize::Zeroizing;

use crate::error::{AppError, ErrorCode};

pub const KEYRING_SERVICE: &str = "XMapSeek";
pub const KEYRING_ACCOUNT_OPENAI: &str = "openai_api_key";

/// Abstraction over OS credential storage so secrets never touch SQLite, disk, or logs.
pub trait Keystore: Send + Sync {
    fn set_api_key(&self, secret: &str) -> Result<(), AppError>;
    fn has_api_key(&self) -> Result<bool, AppError>;
    fn get_api_key(&self) -> Result<Option<Zeroizing<String>>, AppError>;
    fn clear_api_key(&self) -> Result<(), AppError>;
}

/// Production keystore backed by the OS keyring (Windows Credential Manager).
/// Never falls back to plaintext storage when the OS keyring is unavailable.
#[derive(Debug, Clone)]
pub struct OsKeyringStore {
    service: String,
    account: String,
}

impl Default for OsKeyringStore {
    fn default() -> Self {
        Self {
            service: KEYRING_SERVICE.to_string(),
            account: KEYRING_ACCOUNT_OPENAI.to_string(),
        }
    }
}

impl OsKeyringStore {
    pub fn new(service: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
        }
    }

    fn entry(&self) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(&self.service, &self.account).map_err(map_keyring_err)
    }
}

fn map_keyring_err(err: keyring::Error) -> AppError {
    match err {
        keyring::Error::NoDefaultStore
        | keyring::Error::PlatformFailure(_)
        | keyring::Error::NoStorageAccess(_) => AppError::new(
            ErrorCode::KeychainUnavailable,
            "OS credential store is unavailable",
        ),
        keyring::Error::Invalid(_, _) | keyring::Error::TooLong(_, _) => {
            AppError::invalid_argument("secret", "Credential value is invalid")
        }
        keyring::Error::BadEncoding(_) => AppError::new(
            ErrorCode::KeychainUnavailable,
            "OS credential store returned invalid encoding",
        ),
        _ => AppError::new(
            ErrorCode::KeychainUnavailable,
            "OS credential store operation failed",
        ),
    }
}

impl Keystore for OsKeyringStore {
    fn set_api_key(&self, secret: &str) -> Result<(), AppError> {
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid_argument(
                "secret",
                "API key must not be empty",
            ));
        }
        let entry = self.entry()?;
        entry.set_password(trimmed).map_err(map_keyring_err)
    }

    fn has_api_key(&self) -> Result<bool, AppError> {
        Ok(self.get_api_key()?.is_some())
    }

    fn get_api_key(&self) -> Result<Option<Zeroizing<String>>, AppError> {
        let entry = self.entry()?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring_err(err)),
        }
    }

    fn clear_api_key(&self) -> Result<(), AppError> {
        let entry = self.entry()?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_keyring_err(err)),
        }
    }
}

/// In-memory keystore for isolated tests (with toggleable unavailability simulation).
#[derive(Debug, Default)]
pub struct MemoryKeystore {
    secret: Arc<RwLock<Option<Zeroizing<String>>>>,
    available: Arc<RwLock<bool>>,
}

impl MemoryKeystore {
    pub fn new() -> Self {
        Self {
            secret: Arc::new(RwLock::new(None)),
            available: Arc::new(RwLock::new(true)),
        }
    }

    pub fn unavailable() -> Self {
        Self {
            secret: Arc::new(RwLock::new(None)),
            available: Arc::new(RwLock::new(false)),
        }
    }

    pub fn set_available(&self, available: bool) {
        if let Ok(mut guard) = self.available.write() {
            *guard = available;
        }
    }

    fn ensure_available(&self) -> Result<(), AppError> {
        let ok = self
            .available
            .read()
            .map_err(|_| AppError::internal("Keystore lock poisoned"))?;
        if !*ok {
            return Err(AppError::new(
                ErrorCode::KeychainUnavailable,
                "OS credential store is unavailable",
            ));
        }
        Ok(())
    }
}

impl Keystore for MemoryKeystore {
    fn set_api_key(&self, secret: &str) -> Result<(), AppError> {
        self.ensure_available()?;
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid_argument(
                "secret",
                "API key must not be empty",
            ));
        }
        let mut guard = self
            .secret
            .write()
            .map_err(|_| AppError::internal("Keystore lock poisoned"))?;
        *guard = Some(Zeroizing::new(trimmed.to_string()));
        Ok(())
    }

    fn has_api_key(&self) -> Result<bool, AppError> {
        self.ensure_available()?;
        let guard = self
            .secret
            .read()
            .map_err(|_| AppError::internal("Keystore lock poisoned"))?;
        Ok(guard.is_some())
    }

    fn get_api_key(&self) -> Result<Option<Zeroizing<String>>, AppError> {
        self.ensure_available()?;
        let guard = self
            .secret
            .read()
            .map_err(|_| AppError::internal("Keystore lock poisoned"))?;
        Ok(guard.clone())
    }

    fn clear_api_key(&self) -> Result<(), AppError> {
        self.ensure_available()?;
        let mut guard = self
            .secret
            .write()
            .map_err(|_| AppError::internal("Keystore lock poisoned"))?;
        *guard = None;
        Ok(())
    }
}
