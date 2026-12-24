pub mod download;
pub mod manager;
pub mod manifest;
pub mod ollama;
pub mod onnx;
pub mod openai;
pub mod vector;
pub mod worker;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::dto::{ModelTier, SemanticProvider};
use crate::error::{AppError, ErrorCode};

pub const DEFAULT_EMBED_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Purpose {
    Query,
    Document,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Locality {
    LocalOnnx,
    LocalLoopback,
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PoolingKind {
    Cls,
    Mean,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSpec {
    pub model_id: String,
    pub provider: SemanticProvider,
    pub tier: Option<ModelTier>,
    pub display_name: String,
    pub dim: usize,
    pub max_tokens: usize,
    pub locality: Locality,
    pub schema_version: u32,
}

pub trait Embedder: Send + Sync {
    fn model(&self) -> &ModelSpec;
    fn embed(&self, purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError>;
}

/// Computes deterministic model identity (`design.md §2.2 & §5.3`).
/// Any change to provider, model name, revision/manifest digest, or schema version
/// yields a distinct `model_id`, preventing stale vector reuse.
pub fn provider_str(provider: SemanticProvider) -> &'static str {
    match provider {
        SemanticProvider::Off => "off",
        SemanticProvider::Onnx => "onnx",
        SemanticProvider::Ollama => "ollama",
        SemanticProvider::Openai => "openai",
    }
}

pub fn tier_str(tier: ModelTier) -> &'static str {
    match tier {
        ModelTier::Fast => "fast",
        ModelTier::Precise => "precise",
    }
}

pub fn compute_model_id(
    provider: SemanticProvider,
    model_name: &str,
    revision_or_digest: &str,
    schema_version: u32,
) -> String {
    let provider_tag = provider_str(provider);
    let clean_name = model_name.trim();
    let rev = revision_or_digest.trim();
    if rev.is_empty() {
        format!("{provider_tag}:{clean_name}#s{schema_version}")
    } else {
        format!("{provider_tag}:{clean_name}@{rev}#s{schema_version}")
    }
}

/// Computes a short deterministic digest for provider config fields (e.g., endpoint + model).
pub fn short_config_digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let bytes = hasher.finalize();
    bytes[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

/// L2-normalizes a vector in-place. Rejects empty, non-finite, or near-zero norm vectors.
pub fn l2_normalize_in_place(vec: &mut [f32]) -> Result<(), AppError> {
    if vec.is_empty() {
        return Err(AppError::new(
            ErrorCode::ProviderError,
            "Embedding vector must not be empty",
        ));
    }
    let mut sq_sum: f64 = 0.0;
    for &v in vec.iter() {
        if !v.is_finite() {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                "Embedding vector contains non-finite value",
            ));
        }
        sq_sum += (v as f64) * (v as f64);
    }
    let norm = sq_sum.sqrt();
    if !norm.is_finite() || norm <= 1e-12 {
        return Err(AppError::new(
            ErrorCode::ProviderError,
            "Embedding vector has zero norm",
        ));
    }
    let inv = (1.0 / norm) as f32;
    for v in vec.iter_mut() {
        *v *= inv;
    }
    Ok(())
}

/// Validates expected vector dimension and L2-normalizes a copy.
pub fn validate_and_normalize_vector(
    mut vec: Vec<f32>,
    expected_dim: Option<usize>,
) -> Result<Vec<f32>, AppError> {
    if let Some(dim) = expected_dim {
        if vec.len() != dim {
            return Err(AppError::new(
                ErrorCode::ProviderError,
                format!(
                    "Embedding dimension mismatch: expected {dim}, got {}",
                    vec.len()
                ),
            ));
        }
    }
    l2_normalize_in_place(&mut vec)?;
    Ok(vec)
}

pub fn is_loopback_host(url: &Url) -> bool {
    match url.host_str() {
        Some("localhost") => true,
        Some(host) => {
            let trimmed = host.trim_start_matches('[').trim_end_matches(']');
            trimmed
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        }
        None => false,
    }
}
