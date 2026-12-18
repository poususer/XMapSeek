use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use url::Url;
use zeroize::Zeroizing;

use crate::desktop::keystore::Keystore;
use crate::dto::{SemanticConnectionTestResult, SemanticProvider};
use crate::error::{AppError, ErrorCode};
use crate::semantic::{
    compute_model_id, is_loopback_host, short_config_digest, validate_and_normalize_vector,
    Embedder, Locality, ModelSpec, Purpose, DEFAULT_EMBED_SCHEMA_VERSION,
};

pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
const OPENAI_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const OPENAI_REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub base_url: String,
    pub model: String,
    pub cloud_consent: bool,
    pub expected_dim: Option<usize>,
    pub max_tokens: usize,
    pub schema_version: u32,
}

impl OpenAiConfig {
    pub fn new(
        base_url: Option<&str>,
        model: &str,
        cloud_consent: bool,
        expected_dim: Option<usize>,
        schema_version: u32,
    ) -> Result<Self, AppError> {
        if !cloud_consent {
            return Err(AppError::new(
                ErrorCode::ConsentRequired,
                "Cloud consent is required before enabling OpenAI-compatible embeddings",
            ));
        }
        let normalized_url = validate_openai_base_url(base_url.unwrap_or(DEFAULT_OPENAI_BASE_URL))?;
        let clean_model = model.trim();
        if clean_model.is_empty() {
            return Err(AppError::invalid_argument(
                "model",
                "OpenAI-compatible model name must not be empty",
            ));
        }
        Ok(Self {
            base_url: normalized_url,
            model: clean_model.to_string(),
            cloud_consent,
            expected_dim,
            max_tokens: 8191,
            schema_version,
        })
    }
}

/// Enforces HTTPS on remote endpoints (loopback HTTP allowed for local compatible gateways/stubs),
/// forbids embedded credentials, and returns the canonical embeddings endpoint URL.
pub fn validate_openai_base_url(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(format!("{DEFAULT_OPENAI_BASE_URL}/embeddings"));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| AppError::invalid_argument("baseUrl", "Invalid OpenAI-compatible base URL"))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::invalid_argument(
            "baseUrl",
            "Endpoint URL must not contain embedded credentials",
        ));
    }
    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback_host(&parsed) => {}
        "http" => {
            return Err(AppError::invalid_argument(
                "baseUrl",
                "Remote OpenAI-compatible endpoints must use HTTPS",
            ));
        }
        _ => {
            return Err(AppError::invalid_argument(
                "baseUrl",
                "OpenAI-compatible endpoint must use HTTPS",
            ));
        }
    }

    let clean = parsed.as_str().trim_end_matches('/');
    if clean.ends_with("/embeddings") {
        Ok(clean.to_string())
    } else {
        Ok(format!("{clean}/embeddings"))
    }
}

#[derive(Serialize)]
struct OpenAiEmbedRequest<'a> {
    model: &'a str,
    input: &'a [String],
    encoding_format: &'static str,
}

#[derive(Deserialize)]
pub struct OpenAiEmbedResponse {
    pub data: Vec<OpenAiEmbedItem>,
}

#[derive(Deserialize)]
pub struct OpenAiEmbedItem {
    pub index: usize,
    pub embedding: Vec<f32>,
}

#[derive(Clone, Default)]
pub struct OpenAiCancelSignal {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl OpenAiCancelSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    async fn wait_cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            tokio::select! {
                _ = self.notify.notified() => {},
                _ = tokio::time::sleep(Duration::from_millis(50)) => {},
            }
        }
    }
}

pub struct OpenAiEmbedder {
    config: OpenAiConfig,
    spec: ModelSpec,
    keystore: Arc<dyn Keystore>,
    client: reqwest::Client,
    cancel_signal: OpenAiCancelSignal,
}

impl OpenAiEmbedder {
    pub fn new(config: OpenAiConfig, keystore: Arc<dyn Keystore>) -> Result<Self, AppError> {
        Self::with_cancel_signal(config, keystore, OpenAiCancelSignal::new())
    }

    pub fn with_cancel_signal(
        config: OpenAiConfig,
        keystore: Arc<dyn Keystore>,
        cancel_signal: OpenAiCancelSignal,
    ) -> Result<Self, AppError> {
        if !config.cloud_consent {
            return Err(AppError::new(
                ErrorCode::ConsentRequired,
                "Cloud consent is required",
            ));
        }
        let model_id = compute_model_id(
            SemanticProvider::Openai,
            &config.model,
            &short_config_digest(&[&config.base_url]),
            config.schema_version,
        );

        // Never forward Authorization headers across origin redirects.
        let redirect_policy = Policy::custom(|attempt| {
            if let Some(prev) = attempt.previous().first() {
                if attempt.url().origin() != prev.origin() {
                    return attempt.error("Cross-origin redirect blocked for OpenAI request");
                }
            }
            if attempt.previous().len() >= 2 {
                attempt.stop()
            } else {
                attempt.follow()
            }
        });

        let client = reqwest::Client::builder()
            .connect_timeout(OPENAI_CONNECT_TIMEOUT)
            .timeout(OPENAI_REQUEST_TIMEOUT)
            .redirect(redirect_policy)
            .build()
            .map_err(|e| AppError::internal(format!("Failed to build HTTP client: {e}")))?;

        let spec = ModelSpec {
            model_id,
            provider: SemanticProvider::Openai,
            tier: None,
            display_name: format!("OpenAI ({})", config.model),
            dim: config.expected_dim.unwrap_or(0),
            max_tokens: config.max_tokens,
            locality: Locality::Cloud,
            schema_version: config.schema_version,
        };

        Ok(Self {
            config,
            spec,
            keystore,
            client,
            cancel_signal,
        })
    }

    pub fn from_raw(
        base_url: Option<&str>,
        model: &str,
        cloud_consent: bool,
        expected_dim: Option<usize>,
        keystore: Arc<dyn Keystore>,
    ) -> Result<Self, AppError> {
        Self::from_raw_with_cancel(
            base_url,
            model,
            cloud_consent,
            expected_dim,
            keystore,
            OpenAiCancelSignal::new(),
        )
    }

    pub fn from_raw_with_cancel(
        base_url: Option<&str>,
        model: &str,
        cloud_consent: bool,
        expected_dim: Option<usize>,
        keystore: Arc<dyn Keystore>,
        cancel_signal: OpenAiCancelSignal,
    ) -> Result<Self, AppError> {
        let cfg = OpenAiConfig::new(
            base_url,
            model,
            cloud_consent,
            expected_dim,
            DEFAULT_EMBED_SCHEMA_VERSION,
        )?;
        Self::with_cancel_signal(cfg, keystore, cancel_signal)
    }

    pub fn test_connection(&self) -> SemanticConnectionTestResult {
        let started = Instant::now();
        match self.embed(Purpose::Query, &["xmapseek_probe".to_string()]) {
            Ok(vecs) => SemanticConnectionTestResult {
                ok: true,
                dim: vecs.first().map(|v| v.len() as u32),
                latency_ms: Some(started.elapsed().as_millis() as u64),
                error: None,
            },
            Err(err) => SemanticConnectionTestResult {
                ok: false,
                dim: None,
                latency_ms: Some(started.elapsed().as_millis() as u64),
                error: Some(err.message),
            },
        }
    }

    fn send_embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if !self.config.cloud_consent {
            return Err(AppError::new(
                ErrorCode::ConsentRequired,
                "Cloud consent is required",
            ));
        }
        if self.cancel_signal.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "OpenAI embedding request cancelled",
            ));
        }

        let secret = self.keystore.get_api_key()?.ok_or_else(|| {
            AppError::new(
                ErrorCode::ProviderError,
                "API key is missing from OS credential store",
            )
        })?;

        let auth_value = Zeroizing::new(format!("Bearer {}", secret.as_str()));
        let mut headers = HeaderMap::new();
        let auth_header = HeaderValue::from_str(&auth_value).map_err(|_| {
            AppError::invalid_argument("secret", "API key contains invalid HTTP header characters")
        })?;
        headers.insert(AUTHORIZATION, auth_header);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| AppError::internal(format!("Failed to build OpenAI HTTP runtime: {e}")))?;

        rt.block_on(self.send_embed_async(texts, headers))
    }

    async fn send_embed_async(
        &self,
        texts: &[String],
        headers: HeaderMap,
    ) -> Result<Vec<Vec<f32>>, AppError> {
        if self.cancel_signal.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "OpenAI embedding request cancelled",
            ));
        }

        let body = OpenAiEmbedRequest {
            model: &self.config.model,
            input: texts,
            encoding_format: "float",
        };

        let resp = tokio::select! {
            biased;
            _ = self.cancel_signal.wait_cancelled() => {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "OpenAI embedding request cancelled",
                ));
            }
            res = self
                .client
                .post(&self.config.base_url)
                .headers(headers)
                .json(&body)
                .send() => {
                res.map_err(|err| {
                    if err.is_timeout() {
                        AppError::new(ErrorCode::Timeout, "OpenAI embedding request timed out")
                    } else {
                        AppError::new(
                            ErrorCode::ProviderError,
                            "OpenAI-compatible embedding request failed",
                        )
                    }
                })?
            }
        };

        let status = resp.status();
        if !status.is_success() {
            let code_num = status.as_u16();
            let msg = match code_num {
                401 | 403 => format!("OpenAI authentication failed (HTTP {code_num})"),
                429 => "OpenAI rate limit exceeded (HTTP 429)".to_string(),
                _ => format!("OpenAI endpoint returned HTTP {code_num}"),
            };
            return Err(AppError::new(ErrorCode::ProviderError, msg));
        }

        let raw_bytes = tokio::select! {
            biased;
            _ = self.cancel_signal.wait_cancelled() => {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "OpenAI embedding request cancelled",
                ));
            }
            res = resp.bytes() => {
                res.map_err(|err| {
                    if err.is_timeout() {
                        AppError::new(ErrorCode::Timeout, "OpenAI embedding response timed out")
                    } else {
                        AppError::new(
                            ErrorCode::ProviderError,
                            "Failed to read OpenAI embeddings response",
                        )
                    }
                })?
            }
        };

        if self.cancel_signal.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "OpenAI embedding request cancelled",
            ));
        }

        let parsed: OpenAiEmbedResponse = serde_json::from_slice(&raw_bytes).map_err(|_| {
            AppError::new(
                ErrorCode::ProviderError,
                "Invalid JSON response from OpenAI embeddings endpoint",
            )
        })?;

        restore_ordered_openai_embeddings(parsed, texts.len(), self.config.expected_dim)
    }
}

pub fn restore_ordered_openai_embeddings(
    resp: OpenAiEmbedResponse,
    expected_count: usize,
    expected_dim: Option<usize>,
) -> Result<Vec<Vec<f32>>, AppError> {
    if resp.data.len() != expected_count {
        return Err(AppError::new(
            ErrorCode::ProviderError,
            format!(
                "OpenAI returned {} items for {} inputs",
                resp.data.len(),
                expected_count
            ),
        ));
    }

    let mut slots: Vec<Option<Vec<f32>>> = vec![None; expected_count];
    let mut dim_target = expected_dim;

    for item in resp.data {
        if item.index >= expected_count {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                format!(
                    "OpenAI embedding index {} out of bounds (expected < {expected_count})",
                    item.index
                ),
            ));
        }
        if slots[item.index].is_some() {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                format!("OpenAI returned duplicate embedding index {}", item.index),
            ));
        }

        let dim = item.embedding.len();
        if let Some(exp) = dim_target {
            if dim != exp {
                return Err(AppError::new(
                    ErrorCode::ProviderError,
                    format!("OpenAI embedding dimension drift: expected {exp}, got {dim}"),
                ));
            }
        } else if dim == 0 {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                "OpenAI returned empty embedding vector",
            ));
        } else {
            dim_target = Some(dim);
        }

        let normalized = validate_and_normalize_vector(item.embedding, dim_target)?;
        slots[item.index] = Some(normalized);
    }

    slots
        .into_iter()
        .enumerate()
        .map(|(idx, slot)| {
            slot.ok_or_else(|| {
                AppError::new(
                    ErrorCode::ProviderError,
                    format!("OpenAI response missing embedding for index {idx}"),
                )
            })
        })
        .collect()
}

impl Embedder for OpenAiEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let owned = texts.to_vec();
        if tokio::runtime::Handle::try_current().is_ok() {
            std::thread::scope(|s| {
                s.spawn(|| self.send_embed(&owned))
                    .join()
                    .map_err(|_| AppError::internal("OpenAI HTTP thread panicked"))?
            })
        } else {
            self.send_embed(&owned)
        }
    }
}
