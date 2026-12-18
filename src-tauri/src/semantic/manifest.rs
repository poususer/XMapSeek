use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dto::{
    ModelDownloadSource, ModelPackageState, ModelPackageStatus, ModelTier, SemanticProvider,
};
use crate::error::{AppError, ErrorCode};
use crate::semantic::onnx::OnnxModelConfig;
use crate::semantic::{compute_model_id, PoolingKind};

pub const EMBEDDED_MANIFEST_JSON: &str = include_str!("models.manifest.json");
pub const VERIFIED_MARKER_FILE: &str = ".manifest_verified.sha256";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorUrls {
    pub huggingface: String,
    pub hf_mirror: String,
    pub modelscope: String,
}

impl MirrorUrls {
    pub fn url_for(&self, source: ModelDownloadSource) -> Option<&str> {
        match source {
            ModelDownloadSource::Auto => None,
            ModelDownloadSource::Huggingface => Some(self.huggingface.as_str()),
            ModelDownloadSource::HfMirror => Some(self.hf_mirror.as_str()),
            ModelDownloadSource::Modelscope => Some(self.modelscope.as_str()),
        }
    }

    pub fn candidate_sources(source: ModelDownloadSource) -> Vec<ModelDownloadSource> {
        match source {
            ModelDownloadSource::Auto => vec![
                ModelDownloadSource::Huggingface,
                ModelDownloadSource::HfMirror,
                ModelDownloadSource::Modelscope,
            ],
            specific => vec![specific],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFileSpec {
    pub local_name: String,
    pub size: u64,
    pub sha256: String,
    pub mirrors: MirrorUrls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestModelSpec {
    pub tier: ModelTier,
    pub name: String,
    pub repo_id: String,
    pub revision: String,
    pub display_name: String,
    pub dim: usize,
    pub pooling: PoolingKind,
    pub max_tokens: usize,
    pub schema_version: u32,
    pub query_prefix: String,
    pub doc_prefix: String,
    pub files: Vec<ModelFileSpec>,
}

impl ManifestModelSpec {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn model_id(&self) -> String {
        let short_rev = &self.revision[..self.revision.len().min(12)];
        compute_model_id(
            SemanticProvider::Onnx,
            &self.name,
            short_rev,
            self.schema_version,
        )
    }

    pub fn to_onnx_config(&self) -> OnnxModelConfig {
        OnnxModelConfig {
            model_id: self.model_id(),
            tier: Some(self.tier),
            display_name: self.display_name.clone(),
            dim: self.dim,
            max_tokens: self.max_tokens,
            pooling: self.pooling,
            query_prefix: self.query_prefix.clone(),
            doc_prefix: self.doc_prefix.clone(),
            schema_version: self.schema_version,
        }
    }

    pub fn package_digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.model_id().as_bytes());
        for f in &self.files {
            hasher.update(b"|");
            hasher.update(f.local_name.as_bytes());
            hasher.update(b":");
            hasher.update(f.sha256.as_bytes());
        }
        format!("{:x}", hasher.finalize())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelManifest {
    pub manifest_version: u32,
    pub signature_alg: String,
    pub models: Vec<ManifestModelSpec>,
}

impl ModelManifest {
    pub fn load_embedded() -> Result<Self, AppError> {
        Self::from_json_str(EMBEDDED_MANIFEST_JSON)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, AppError> {
        let manifest: Self = serde_json::from_str(raw).map_err(|_| {
            AppError::new(
                ErrorCode::ModelInvalid,
                "Failed to parse models.manifest.json",
            )
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        if self.manifest_version == 0 || self.models.is_empty() {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "Model manifest is empty or unsupported version",
            ));
        }
        for model in &self.models {
            if model.dim == 0 || model.max_tokens == 0 || model.schema_version == 0 {
                return Err(AppError::new(
                    ErrorCode::ModelInvalid,
                    "Model manifest entry has invalid dimensions or version",
                ));
            }
            let has_onnx = model.files.iter().any(|f| f.local_name == "model.onnx");
            let has_tok = model.files.iter().any(|f| f.local_name == "tokenizer.json");
            if !has_onnx || !has_tok {
                return Err(AppError::new(
                    ErrorCode::ModelInvalid,
                    "Model manifest entry missing required model.onnx or tokenizer.json",
                ));
            }
            for file in &model.files {
                if !is_safe_local_name(&file.local_name) {
                    return Err(AppError::new(
                        ErrorCode::ModelInvalid,
                        "Model manifest contains unsafe file path",
                    ));
                }
                if file.sha256.len() != 64 || !file.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(AppError::new(
                        ErrorCode::ModelInvalid,
                        "Model manifest contains invalid SHA-256 digest",
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn model_for_tier(&self, tier: ModelTier) -> Result<&ManifestModelSpec, AppError> {
        self.models
            .iter()
            .find(|m| m.tier == tier)
            .ok_or_else(|| AppError::not_found("Requested model tier not in manifest"))
    }
}

fn is_safe_local_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name != "."
}

pub fn tier_dir_name(tier: ModelTier) -> &'static str {
    match tier {
        ModelTier::Fast => "fast",
        ModelTier::Precise => "precise",
    }
}

pub fn installed_model_dir(models_root: &Path, tier: ModelTier) -> PathBuf {
    models_root.join(tier_dir_name(tier))
}

pub fn staging_model_dir(models_root: &Path, tier: ModelTier) -> PathBuf {
    models_root.join(".staging").join(tier_dir_name(tier))
}

pub fn backup_model_dir(models_root: &Path, tier: ModelTier) -> PathBuf {
    models_root.join(".backup").join(tier_dir_name(tier))
}

/// Inspects the installed and staging directories for `model` without hashing large weights
/// on every status poll (verifying presence, byte sizes, and the package verification marker).
pub fn inspect_package_status(models_root: &Path, model: &ManifestModelSpec) -> ModelPackageStatus {
    let total = model.total_bytes();
    let installed_dir = installed_model_dir(models_root, model.tier);
    if installed_dir.is_dir() {
        let mut installed_bytes = 0u64;
        let mut all_match_size = true;
        for f in &model.files {
            match std::fs::metadata(installed_dir.join(&f.local_name)) {
                Ok(meta) if meta.is_file() => {
                    installed_bytes += meta.len();
                    if meta.len() != f.size {
                        all_match_size = false;
                    }
                }
                _ => {
                    all_match_size = false;
                }
            }
        }
        let marker_ok = std::fs::read_to_string(installed_dir.join(VERIFIED_MARKER_FILE))
            .is_ok_and(|s| s.trim() == model.package_digest());

        if all_match_size && marker_ok {
            return ModelPackageStatus {
                tier: model.tier,
                state: ModelPackageState::Installed,
                bytes: total,
                total,
            };
        }
        return ModelPackageStatus {
            tier: model.tier,
            state: ModelPackageState::Invalid,
            bytes: installed_bytes,
            total,
        };
    }

    let staging_dir = staging_model_dir(models_root, model.tier);
    if staging_dir.is_dir() {
        let mut partial_bytes = 0u64;
        for f in &model.files {
            if let Ok(meta) = std::fs::metadata(staging_dir.join(&f.local_name)) {
                partial_bytes += meta.len();
            } else if let Ok(meta) =
                std::fs::metadata(staging_dir.join(format!("{}.part", f.local_name)))
            {
                partial_bytes += meta.len();
            }
        }
        if partial_bytes > 0 {
            return ModelPackageStatus {
                tier: model.tier,
                state: ModelPackageState::Partial,
                bytes: partial_bytes.min(total),
                total,
            };
        }
    }

    ModelPackageStatus {
        tier: model.tier,
        state: ModelPackageState::Missing,
        bytes: 0,
        total,
    }
}

/// Computes lowercase hex SHA-256 of a file on disk using buffered streaming reads.
pub fn compute_file_sha256(path: &Path) -> Result<String, AppError> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}
