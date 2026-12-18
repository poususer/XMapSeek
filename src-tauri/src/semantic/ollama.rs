use std::time::{Duration, Instant};

use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::dto::{SemanticConnectionTestResult, SemanticProvider};
use crate::error::{AppError, ErrorCode};
use crate::semantic::{
    compute_model_id, is_loopback_host, short_config_digest, validate_and_normalize_vector,
    Embedder, Locality, ModelSpec, Purpose, DEFAULT_EMBED_SCHEMA_VERSION,
};

pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434";
const OLLAMA_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const OLLAMA_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub base_url: String,
    pub model: String,
    pub expected_dim: Option<usize>,
    pub max_tokens: usize,
    pub schema_version: u32,
}

impl OllamaConfig {
    pub fn new(
        base_url: Option<&str>,
        model: &str,
        expected_dim: Option<usize>,
        schema_version: u32,
    ) -> Result<Self, AppError> {
        let normalized_url = validate_ollama_base_url(base_url.unwrap_or(DEFAULT_OLLAMA_BASE_URL))?;
        let clean_model = model.trim();
        if clean_model.is_empty() {
            return Err(AppError::invalid_argument(
                "model",
                "Ollama model name must not be empty",
            ));
        }
        Ok(Self {
            base_url: normalized_url,
            model: clean_model.to_string(),
            expected_dim,
            max_tokens: 8192,
            schema_version,
        })
    }
}

/// Validates that Ollama endpoint uses HTTP/HTTPS strictly on a loopback address
/// (`127.0.0.1`, `localhost`, `[::1]`) without embedded credentials.
pub fn validate_ollama_base_url(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_OLLAMA_BASE_URL.to_string());
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| AppError::invalid_argument("baseUrl", "Invalid Ollama endpoint URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::invalid_argument(
            "baseUrl",
            "Ollama endpoint must use http or https",
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::invalid_argument(
            "baseUrl",
            "Endpoint URL must not contain embedded credentials",
        ));
    }
    if !is_loopback_host(&parsed) {
        return Err(AppError::invalid_argument(
            "baseUrl",
            "Ollama endpoint must use a loopback address (127.0.0.1 or localhost)",
        ));
    }
    let normalized = parsed.as_str().trim_end_matches('/').to_string();
    Ok(normalized)
}

#[derive(Serialize)]
struct OllamaEmbedRequest<'a> {
    model: &'a str,
    input: &'a [String],
    truncate: bool,
}

#[derive(Deserialize)]
struct OllamaEmbedResponse {
    embeddings: Vec<Vec<f32>>,
}

pub struct OllamaEmbedder {
    config: OllamaConfig,
    spec: ModelSpec,
    client: reqwest::blocking::Client,
}

impl OllamaEmbedder {
    pub fn new(config: OllamaConfig) -> Result<Self, AppError> {
        let model_id = compute_model_id(
            SemanticProvider::Ollama,
            &config.model,
            &short_config_digest(&[&config.base_url]),
            config.schema_version,
        );
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(OLLAMA_CONNECT_TIMEOUT)
            .timeout(OLLAMA_REQUEST_TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|e| AppError::internal(format!("Failed to build HTTP client: {e}")))?;

        let spec = ModelSpec {
            model_id,
            provider: SemanticProvider::Ollama,
            tier: None,
            display_name: format!("Ollama ({})", config.model),
            dim: config.expected_dim.unwrap_or(0),
            max_tokens: config.max_tokens,
            locality: Locality::LocalLoopback,
            schema_version: config.schema_version,
        };

        Ok(Self {
            config,
            spec,
            client,
        })
    }

    pub fn from_raw(
        base_url: Option<&str>,
        model: &str,
        expected_dim: Option<usize>,
    ) -> Result<Self, AppError> {
        let cfg = OllamaConfig::new(base_url, model, expected_dim, DEFAULT_EMBED_SCHEMA_VERSION)?;
        Self::new(cfg)
    }

    /// Probes the local Ollama server with a single short text and returns dimension + latency.
    pub fn test_connection(&self) -> SemanticConnectionTestResult {
        let started = Instant::now();
        match self.embed(Purpose::Query, &["xmapseek_probe".to_string()]) {
            Ok(vecs) => {
                let dim = vecs.first().map(|v| v.len() as u32);
                SemanticConnectionTestResult {
                    ok: true,
                    dim,
                    latency_ms: Some(started.elapsed().as_millis() as u64),
                    error: None,
                }
            }
            Err(err) => SemanticConnectionTestResult {
                ok: false,
                dim: None,
                latency_ms: Some(started.elapsed().as_millis() as u64),
                error: Some(err.message),
            },
        }
    }

    fn send_embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        let endpoint = format!("{}/api/embed", self.config.base_url);
        let body = OllamaEmbedRequest {
            model: &self.config.model,
            input: texts,
            truncate: false,
        };

        let resp = self
            .client
            .post(&endpoint)
            .json(&body)
            .send()
            .map_err(|err| {
                if err.is_timeout() {
                    AppError::new(ErrorCode::Timeout, "Ollama request timed out")
                } else if err.is_connect() {
                    AppError::new(
                        ErrorCode::Offline,
                        "Local Ollama service is offline or unreachable",
                    )
                } else {
                    AppError::new(ErrorCode::ProviderError, "Ollama request failed")
                }
            })?;

        let status = resp.status();
        if !status.is_success() {
            let code = if status.as_u16() == 404 {
                ErrorCode::ModelInvalid
            } else {
                ErrorCode::ProviderError
            };
            return Err(AppError::new(
                code,
                format!("Ollama returned HTTP {}", status.as_u16()),
            ));
        }

        let parsed: OllamaEmbedResponse = resp.json().map_err(|_| {
            AppError::new(
                ErrorCode::ProviderError,
                "Invalid JSON payload from Ollama /api/embed",
            )
        })?;

        if parsed.embeddings.len() != texts.len() {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                format!(
                    "Ollama returned {} embeddings for {} inputs",
                    parsed.embeddings.len(),
                    texts.len()
                ),
            ));
        }

        let mut expected_dim = self.config.expected_dim;
        let mut normalized = Vec::with_capacity(parsed.embeddings.len());
        for raw_vec in parsed.embeddings {
            let dim = raw_vec.len();
            if let Some(exp) = expected_dim {
                if dim != exp {
                    return Err(AppError::new(
                        ErrorCode::ProviderError,
                        format!("Ollama embedding dimension drift: expected {exp}, got {dim}"),
                    ));
                }
            } else if dim == 0 {
                return Err(AppError::new(
                    ErrorCode::ProviderError,
                    "Ollama returned empty embedding vector",
                ));
            } else {
                expected_dim = Some(dim);
            }
            normalized.push(validate_and_normalize_vector(raw_vec, expected_dim)?);
        }

        Ok(normalized)
    }
}

impl Embedder for OllamaEmbedder {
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
                    .map_err(|_| AppError::internal("Ollama HTTP thread panicked"))?
            })
        } else {
            self.send_embed(&owned)
        }
    }
}
