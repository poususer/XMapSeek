use std::path::Path;
use std::sync::{Mutex, OnceLock};

use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::Tensor;
use tokenizers::{EncodeOptions, PaddingParams, Tokenizer, TruncationParams};

use crate::dto::{ModelTier, SemanticProvider};
use crate::error::{AppError, ErrorCode};
use crate::semantic::{l2_normalize_in_place, Embedder, Locality, ModelSpec, PoolingKind, Purpose};

pub const ONNX_MAX_BATCH: usize = 32;
pub const ONNX_DEFAULT_MAX_TOKENS: usize = 512;

fn ort_model_err<E: std::fmt::Display>(err: E) -> AppError {
    AppError::new(
        ErrorCode::ModelInvalid,
        format!("ONNX Runtime error: {err}"),
    )
}

static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

pub fn shared_ort_environment() -> Result<Environment, AppError> {
    let res = ORT_ENV.get_or_init(|| {
        ort::init()
            .with_name("xmapseek")
            .with_telemetry(false)
            .build()
            .map_err(|e| format!("Failed to initialize ONNX Runtime environment: {e}"))
    });
    match res {
        Ok(env) => Ok(env.clone()),
        Err(msg) => Err(AppError::new(ErrorCode::ModelInvalid, msg.clone())),
    }
}

#[derive(Debug, Clone)]
pub struct OnnxModelConfig {
    pub model_id: String,
    pub tier: Option<ModelTier>,
    pub display_name: String,
    pub dim: usize,
    pub max_tokens: usize,
    pub pooling: PoolingKind,
    pub query_prefix: String,
    pub doc_prefix: String,
    pub schema_version: u32,
}

pub struct OnnxEmbedder {
    spec: ModelSpec,
    config: OnnxModelConfig,
    tokenizer: Tokenizer,
    session: Mutex<Session>,
    wants_token_type_ids: bool,
    wants_attention_mask: bool,
}

impl OnnxEmbedder {
    pub fn load_from_dir(model_dir: &Path, config: OnnxModelConfig) -> Result<Self, AppError> {
        let model_path = model_dir.join("model.onnx");
        let tokenizer_path = model_dir.join("tokenizer.json");
        if !model_path.is_file() || !tokenizer_path.is_file() {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "Missing model.onnx or tokenizer.json in model directory",
            ));
        }

        let tokenizer = tokenizers::from_file(&tokenizer_path).map_err(|e| {
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("Failed to load tokenizer.json: {e}"),
            )
        })?;

        let env = shared_ort_environment()?;
        let session = Session::builder(&env)
            .map_err(ort_model_err)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(ort_model_err)?
            .with_intra_threads(4)
            .map_err(ort_model_err)?
            .commit_from_file(&model_path)
            .map_err(ort_model_err)?;

        Self::from_parts(tokenizer, session, config)
    }

    pub fn load_from_memory(
        model_bytes: &[u8],
        tokenizer_bytes: &[u8],
        config: OnnxModelConfig,
    ) -> Result<Self, AppError> {
        let tokenizer = tokenizers::from_bytes(tokenizer_bytes).map_err(|e| {
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("Failed to parse tokenizer.json: {e}"),
            )
        })?;

        let env = shared_ort_environment()?;
        let session = Session::builder(&env)
            .map_err(ort_model_err)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(ort_model_err)?
            .with_intra_threads(2)
            .map_err(ort_model_err)?
            .commit_from_memory(model_bytes)
            .map_err(ort_model_err)?;

        Self::from_parts(tokenizer, session, config)
    }

    fn from_parts(
        tokenizer: Tokenizer,
        session: Session,
        config: OnnxModelConfig,
    ) -> Result<Self, AppError> {
        let wants_token_type_ids = session
            .inputs()
            .iter()
            .any(|input| input.name() == "token_type_ids");
        let wants_attention_mask = session
            .inputs()
            .iter()
            .any(|input| input.name() == "attention_mask");

        if !session.inputs().iter().any(|i| i.name() == "input_ids") {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "ONNX model missing required 'input_ids' input",
            ));
        }

        let spec = ModelSpec {
            model_id: config.model_id.clone(),
            provider: SemanticProvider::Onnx,
            tier: config.tier,
            display_name: config.display_name.clone(),
            dim: config.dim,
            max_tokens: config.max_tokens,
            locality: Locality::LocalOnnx,
            schema_version: config.schema_version,
        };

        let embedder = Self {
            spec,
            config,
            tokenizer,
            session: Mutex::new(session),
            wants_token_type_ids,
            wants_attention_mask,
        };

        // Trial inference check to verify fixed input/output contract and dimension.
        let probe = embedder.embed_chunk(Purpose::Query, &["probe".to_string()])?;
        if probe.len() != 1 || probe[0].len() != embedder.spec.dim {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "ONNX model failed output dimension assertion",
            ));
        }

        Ok(embedder)
    }

    fn embed_chunk(&self, purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = match purpose {
            Purpose::Query => &self.config.query_prefix,
            Purpose::Document => &self.config.doc_prefix,
        };
        let prefixed: Vec<String> = if prefix.is_empty() {
            texts.to_vec()
        } else {
            texts.iter().map(|t| format!("{prefix}{t}")).collect()
        };

        let encode_opts = EncodeOptions::default()
            .with_truncation(TruncationParams::new(self.config.max_tokens))
            .with_padding(PaddingParams::batch_longest());

        let encodings = self
            .tokenizer
            .encode(prefixed, &encode_opts)
            .wait()
            .map_err(|e| {
                AppError::new(ErrorCode::ModelInvalid, format!("Tokenization failed: {e}"))
            })?;

        let batch = encodings.len();
        let seq_len = encodings.first().map(|e| e.ids().len()).unwrap_or(0);
        if batch == 0 || seq_len == 0 {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "Tokenizer produced empty sequence",
            ));
        }

        let mut input_ids = Vec::with_capacity(batch * seq_len);
        let mut attention_mask = Vec::with_capacity(batch * seq_len);
        let mut token_type_ids = Vec::with_capacity(batch * seq_len);

        for enc in &encodings {
            let ids = enc.ids();
            if ids.len() != seq_len {
                return Err(AppError::new(
                    ErrorCode::ModelInvalid,
                    "Padded encoding lengths do not match",
                ));
            }
            for &id in ids {
                input_ids.push(id as i64);
            }
            if let Some(mask) = enc.attention_mask() {
                for &m in mask {
                    attention_mask.push(m as i64);
                }
            } else {
                attention_mask.extend(std::iter::repeat_n(1_i64, seq_len));
            }
            if let Some(tids) = enc.type_ids() {
                for &tid in tids {
                    token_type_ids.push(tid as i64);
                }
            } else {
                token_type_ids.extend(std::iter::repeat_n(0_i64, seq_len));
            }
        }

        let input_ids_tensor = Tensor::from_array(([batch, seq_len], input_ids))
            .map_err(|e| AppError::internal(format!("Failed to build input_ids tensor: {e}")))?;

        let mut inputs: Vec<(&str, SessionInputValue<'_>)> =
            vec![("input_ids", input_ids_tensor.into())];
        if self.wants_attention_mask {
            let mask_tensor = Tensor::from_array(([batch, seq_len], attention_mask.clone()))
                .map_err(|e| {
                    AppError::internal(format!("Failed to build attention_mask tensor: {e}"))
                })?;
            inputs.push(("attention_mask", mask_tensor.into()));
        }
        if self.wants_token_type_ids {
            let type_tensor =
                Tensor::from_array(([batch, seq_len], token_type_ids)).map_err(|e| {
                    AppError::internal(format!("Failed to build token_type_ids tensor: {e}"))
                })?;
            inputs.push(("token_type_ids", type_tensor.into()));
        }

        let mut session = self
            .session
            .lock()
            .map_err(|_| AppError::internal("ONNX session mutex poisoned"))?;

        let outputs = session.run(inputs).map_err(|e| {
            AppError::new(
                ErrorCode::ProviderError,
                format!("ONNX inference failed: {e}"),
            )
        })?;

        if outputs.len() == 0 {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                "ONNX model returned no outputs",
            ));
        }

        // Prefer named outputs when present, otherwise use output 0.
        let output_val = outputs
            .get("sentence_embedding")
            .or_else(|| outputs.get("last_hidden_state"))
            .unwrap_or(&outputs[0]);

        let (shape, data) = output_val.try_extract_tensor::<f32>().map_err(|e| {
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("Failed to extract f32 output tensor: {e}"),
            )
        })?;

        pool_and_normalize(
            shape,
            data,
            batch,
            seq_len,
            self.config.dim,
            self.config.pooling,
            &attention_mask,
        )
    }
}

impl Embedder for OnnxEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(texts.len());
        for chunk in texts.chunks(ONNX_MAX_BATCH) {
            out.extend(self.embed_chunk(purpose, chunk)?);
        }
        Ok(out)
    }
}

pub fn pool_and_normalize(
    shape: &[i64],
    data: &[f32],
    batch: usize,
    seq_len: usize,
    expected_dim: usize,
    pooling: PoolingKind,
    attention_mask: &[i64],
) -> Result<Vec<Vec<f32>>, AppError> {
    let mut results = Vec::with_capacity(batch);

    match shape {
        [b, d] => {
            if *b as usize != batch || *d as usize != expected_dim {
                return Err(AppError::new(
                    ErrorCode::ModelInvalid,
                    format!(
                        "Unexpected 2D output shape [{b}, {d}], expected [{batch}, {expected_dim}]"
                    ),
                ));
            }
            for i in 0..batch {
                let start = i * expected_dim;
                let mut vec = data[start..start + expected_dim].to_vec();
                l2_normalize_in_place(&mut vec)?;
                results.push(vec);
            }
        }
        [b, s, d] => {
            if *b as usize != batch || *s as usize != seq_len || *d as usize != expected_dim {
                return Err(AppError::new(
                    ErrorCode::ModelInvalid,
                    format!(
                        "Unexpected 3D output shape [{b}, {s}, {d}], expected [{batch}, {seq_len}, {expected_dim}]"
                    ),
                ));
            }
            for i in 0..batch {
                let mut pooled = vec![0.0_f32; expected_dim];
                match pooling {
                    PoolingKind::Cls => {
                        let start = i * seq_len * expected_dim;
                        pooled.copy_from_slice(&data[start..start + expected_dim]);
                    }
                    PoolingKind::Mean => {
                        let mut count = 0.0_f64;
                        for tok in 0..seq_len {
                            let mask = attention_mask[i * seq_len + tok];
                            if mask <= 0 {
                                continue;
                            }
                            count += 1.0;
                            let offset = (i * seq_len + tok) * expected_dim;
                            for (dst, &val) in
                                pooled.iter_mut().zip(&data[offset..offset + expected_dim])
                            {
                                *dst += val;
                            }
                        }
                        if count > 0.0 {
                            let inv = (1.0 / count) as f32;
                            for v in &mut pooled {
                                *v *= inv;
                            }
                        }
                    }
                }
                l2_normalize_in_place(&mut pooled)?;
                results.push(pooled);
            }
        }
        other => {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                format!("Unsupported ONNX output rank {:?}", other),
            ));
        }
    }

    Ok(results)
}
