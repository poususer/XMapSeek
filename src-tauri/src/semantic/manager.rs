use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde::{Deserialize, Serialize};

use tokio::sync::Notify;

use crate::desktop::keystore::{Keystore, OsKeyringStore};
use crate::dto::{
    AppNotificationEvent, ModelDownloadProgressEvent, ModelDownloadSource, ModelPackageState,
    ModelTier, SemanticConfig, SemanticConnectionTestResult, SemanticProgressEvent,
    SemanticProvider, SemanticStatus,
};
use crate::error::{AppError, ErrorCode};
use crate::library::watcher::EventSink;
use crate::semantic::download::{
    download_and_install_model_with_notify, DownloadConfig, DownloadOutcome, DownloadProgressSink,
};
use crate::semantic::manifest::{inspect_package_status, installed_model_dir, ModelManifest};
use crate::semantic::ollama::{OllamaConfig, OllamaEmbedder};
use crate::semantic::onnx::OnnxEmbedder;
use crate::semantic::openai::{OpenAiCancelSignal, OpenAiConfig, OpenAiEmbedder};
use crate::semantic::worker::{QueryActivityGate, SemanticEventSink, SemanticWorker, WorkerConfig};
use crate::semantic::{
    compute_model_id, short_config_digest, Embedder, DEFAULT_EMBED_SCHEMA_VERSION,
};
use crate::storage::embeddings::count_vector_coverage;
use crate::storage::model_registry::{
    get_active_model, set_active_model, upsert_model, UpsertModelInput,
};
use crate::storage::settings::{get_setting, set_setting};
use crate::storage::Storage;

const KEY_SEMANTIC_CONFIG: &str = "semantic_config";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSemanticConfig {
    provider: SemanticProvider,
    onnx_tier: Option<ModelTier>,
    base_url: Option<String>,
    model: Option<String>,
    cloud_consent: Option<bool>,
}

impl From<&SemanticConfig> for PersistedSemanticConfig {
    fn from(c: &SemanticConfig) -> Self {
        Self {
            provider: c.provider,
            onnx_tier: c.onnx_tier,
            base_url: c.base_url.clone(),
            model: c.model.clone(),
            cloud_consent: c.cloud_consent,
        }
    }
}

impl From<PersistedSemanticConfig> for SemanticConfig {
    fn from(p: PersistedSemanticConfig) -> Self {
        Self {
            provider: p.provider,
            onnx_tier: p.onnx_tier,
            base_url: p.base_url,
            model: p.model,
            cloud_consent: p.cloud_consent,
        }
    }
}

pub trait ManagerEventSink:
    SemanticEventSink + DownloadProgressSink + Send + Sync + 'static
{
}
impl<T: SemanticEventSink + DownloadProgressSink + Send + Sync + 'static> ManagerEventSink for T {}

#[derive(Default)]
pub struct NoopManagerSink;

impl SemanticEventSink for NoopManagerSink {
    fn emit_semantic_progress(&self, _event: SemanticProgressEvent) {}
    fn emit_app_notification(&self, _event: AppNotificationEvent) {}
}

impl DownloadProgressSink for NoopManagerSink {
    fn on_progress(&self, _event: ModelDownloadProgressEvent) {}
}

/// Bridges `library::watcher::EventSink` plus semantic-specific events when running under Tauri.
pub struct CompositeEventSink<F1, F2, F3>
where
    F1: Fn(SemanticProgressEvent) + Send + Sync + 'static,
    F2: Fn(ModelDownloadProgressEvent) + Send + Sync + 'static,
    F3: Fn(AppNotificationEvent) + Send + Sync + 'static,
{
    pub on_semantic_progress: F1,
    pub on_model_download: F2,
    pub on_notification: F3,
}

impl<F1, F2, F3> SemanticEventSink for CompositeEventSink<F1, F2, F3>
where
    F1: Fn(SemanticProgressEvent) + Send + Sync + 'static,
    F2: Fn(ModelDownloadProgressEvent) + Send + Sync + 'static,
    F3: Fn(AppNotificationEvent) + Send + Sync + 'static,
{
    fn emit_semantic_progress(&self, event: SemanticProgressEvent) {
        (self.on_semantic_progress)(event);
    }

    fn emit_app_notification(&self, event: AppNotificationEvent) {
        (self.on_notification)(event);
    }
}

impl<F1, F2, F3> DownloadProgressSink for CompositeEventSink<F1, F2, F3>
where
    F1: Fn(SemanticProgressEvent) + Send + Sync + 'static,
    F2: Fn(ModelDownloadProgressEvent) + Send + Sync + 'static,
    F3: Fn(AppNotificationEvent) + Send + Sync + 'static,
{
    fn on_progress(&self, event: ModelDownloadProgressEvent) {
        (self.on_model_download)(event);
    }
}

pub struct WatcherEventForwarder {
    pub watcher_sink: Arc<dyn EventSink>,
}

impl SemanticEventSink for WatcherEventForwarder {
    fn emit_semantic_progress(&self, _event: SemanticProgressEvent) {}
    fn emit_app_notification(&self, event: AppNotificationEvent) {
        self.watcher_sink.emit_app_notification(event);
    }
}

impl DownloadProgressSink for WatcherEventForwarder {
    fn on_progress(&self, _event: ModelDownloadProgressEvent) {}
}

#[derive(Clone)]
pub struct SemanticRuntimeSnapshot {
    pub config: SemanticConfig,
    pub model_id: Option<String>,
    pub embedder: Option<Arc<dyn Embedder>>,
    pub last_error: Option<String>,
}

pub struct SemanticManager {
    storage: Storage,
    models_root: PathBuf,
    manifest: ModelManifest,
    keystore: Arc<dyn Keystore>,
    sink: Arc<dyn ManagerEventSink>,
    query_gate: QueryActivityGate,
    worker: SemanticWorker,
    download_config: DownloadConfig,
    download_lock: Mutex<()>,
    download_cancel: Arc<AtomicBool>,
    download_cancel_notify: Arc<Notify>,
    download_active: Arc<AtomicBool>,
    active_openai_cancel: Mutex<Option<OpenAiCancelSignal>>,
    /// Serializes configuration commits (`apply_config_internal`, key clearing) against OpenAI probes
    /// so a probe can never mint a fresh cancel signal after consent revocation has taken effect.
    config_lock: Mutex<()>,
    state: RwLock<SemanticRuntimeSnapshot>,
}

impl SemanticManager {
    pub fn new(
        storage: Storage,
        models_root: PathBuf,
        sink: Arc<dyn ManagerEventSink>,
    ) -> Result<Self, AppError> {
        let manifest = ModelManifest::load_embedded()?;
        let keystore: Arc<dyn Keystore> = Arc::new(OsKeyringStore::default());
        Self::with_dependencies(
            storage,
            models_root,
            manifest,
            keystore,
            sink,
            WorkerConfig::default(),
            DownloadConfig::default(),
        )
    }

    pub fn with_dependencies(
        storage: Storage,
        models_root: PathBuf,
        manifest: ModelManifest,
        keystore: Arc<dyn Keystore>,
        sink: Arc<dyn ManagerEventSink>,
        worker_config: WorkerConfig,
        download_config: DownloadConfig,
    ) -> Result<Self, AppError> {
        fs_ensure_dir(&models_root)?;
        let query_gate = QueryActivityGate::new();
        let semantic_sink: Arc<dyn SemanticEventSink> = sink.clone();
        let worker = SemanticWorker::start(
            storage.clone(),
            worker_config,
            query_gate.clone(),
            semantic_sink,
        );

        let initial_config = load_persisted_config(&storage)?.unwrap_or(SemanticConfig {
            provider: SemanticProvider::Off,
            onnx_tier: Some(ModelTier::Fast),
            base_url: None,
            model: None,
            cloud_consent: None,
        });

        let mgr = Self {
            storage,
            models_root,
            manifest,
            keystore,
            sink,
            query_gate,
            worker,
            download_config,
            download_lock: Mutex::new(()),
            download_cancel: Arc::new(AtomicBool::new(false)),
            download_cancel_notify: Arc::new(Notify::new()),
            download_active: Arc::new(AtomicBool::new(false)),
            active_openai_cancel: Mutex::new(None),
            config_lock: Mutex::new(()),
            state: RwLock::new(SemanticRuntimeSnapshot {
                config: initial_config.clone(),
                model_id: None,
                embedder: None,
                last_error: None,
            }),
        };

        // Restore persisted provider without failing startup if a model isn't downloaded yet.
        let _ = mgr.apply_config_internal(initial_config, false);
        Ok(mgr)
    }

    pub fn query_gate(&self) -> &QueryActivityGate {
        &self.query_gate
    }

    pub fn worker(&self) -> &SemanticWorker {
        &self.worker
    }

    pub fn models_root(&self) -> &Path {
        &self.models_root
    }

    pub fn manifest(&self) -> &ModelManifest {
        &self.manifest
    }

    pub fn runtime_snapshot(&self) -> SemanticRuntimeSnapshot {
        self.state
            .read()
            .map(|g| g.clone())
            .unwrap_or(SemanticRuntimeSnapshot {
                config: SemanticConfig {
                    provider: SemanticProvider::Off,
                    onnx_tier: None,
                    base_url: None,
                    model: None,
                    cloud_consent: None,
                },
                model_id: None,
                embedder: None,
                last_error: Some("Semantic state lock poisoned".to_string()),
            })
    }

    /// Injects a deterministic embedder for tests and activates it in `model_registry` and worker.
    pub fn activate_custom_embedder_for_test(
        &self,
        config: SemanticConfig,
        embedder: Arc<dyn Embedder>,
    ) -> Result<(), AppError> {
        let spec = embedder.model().clone();
        self.storage.write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: spec.model_id.clone(),
                    kind: provider_str(spec.provider).to_string(),
                    tier: spec.tier.map(tier_str).map(str::to_string),
                    display_name: spec.display_name.clone(),
                    dim: spec.dim as i32,
                    schema_version: spec.schema_version as i32,
                    config_json: "{}".to_string(),
                    is_active: true,
                },
            )?;
            persist_config_tx(conn, &config)
        })?;
        if let Ok(mut g) = self.state.write() {
            g.config = config;
            g.model_id = Some(spec.model_id);
            g.embedder = Some(Arc::clone(&embedder));
            g.last_error = None;
        }
        self.worker.set_embedder(Some(embedder));
        Ok(())
    }

    pub fn get_status(&self) -> Result<SemanticStatus, AppError> {
        let snap = self.runtime_snapshot();
        let packages = self
            .manifest
            .models
            .iter()
            .map(|m| inspect_package_status(&self.models_root, m))
            .collect::<Vec<_>>();

        let (has_api_key, keychain_err) = match self.keystore.has_api_key() {
            Ok(v) => (v, None),
            Err(err) => (false, Some(err.message)),
        };

        let active_model_id = self
            .storage
            .read(|conn| Ok(get_active_model(conn)?.map(|m| m.model_id)))?
            .or_else(|| snap.model_id.clone());

        let (vector_ready, eligible) = self
            .storage
            .read(|conn| count_vector_coverage(conn, active_model_id.as_deref()))?;

        let worker_err = self.worker.snapshot().last_error;
        let last_error = worker_err.or(snap.last_error).or_else(|| {
            if snap.config.provider == SemanticProvider::Openai {
                keychain_err
            } else {
                None
            }
        });

        let ready = match snap.config.provider {
            SemanticProvider::Off => false,
            SemanticProvider::Onnx => {
                let tier = snap.config.onnx_tier.unwrap_or(ModelTier::Fast);
                let installed = packages
                    .iter()
                    .any(|p| p.tier == tier && p.state == ModelPackageState::Installed);
                installed && snap.embedder.is_some()
            }
            SemanticProvider::Ollama => snap.embedder.is_some(),
            SemanticProvider::Openai => {
                snap.embedder.is_some() && snap.config.cloud_consent == Some(true) && has_api_key
            }
        };

        Ok(SemanticStatus {
            config: snap.config,
            model_id: active_model_id,
            ready,
            packages,
            has_api_key,
            last_error,
            vector_ready,
            eligible,
        })
    }

    fn lock_config(&self) -> std::sync::MutexGuard<'_, ()> {
        self.config_lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cancel_inflight_openai(&self) {
        let mut guard = self
            .active_openai_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(sig) = guard.take() {
            sig.cancel();
        }
    }

    /// Registers `next` as the live OpenAI signal and returns the superseded one (if any).
    /// The caller cancels the returned signal only after the new embedder is installed.
    fn install_openai_cancel_signal(&self, next: OpenAiCancelSignal) -> Option<OpenAiCancelSignal> {
        self.active_openai_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(next)
    }

    fn current_or_issue_openai_cancel_signal(&self) -> OpenAiCancelSignal {
        let mut guard = self
            .active_openai_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.as_ref() {
            if !existing.is_cancelled() {
                return existing.clone();
            }
        }
        let fresh = OpenAiCancelSignal::new();
        *guard = Some(fresh.clone());
        fresh
    }

    /// Atomically (w.r.t. config commits) re-validates provider + cloud consent and binds the
    /// probe to the current generation's cancel signal. Returns `None` when no outbound request
    /// may be made.
    fn begin_openai_probe(&self) -> Option<(SemanticRuntimeSnapshot, OpenAiCancelSignal)> {
        let _cfg = self.lock_config();
        let snap = self.runtime_snapshot();
        if snap.config.provider != SemanticProvider::Openai
            || snap.config.cloud_consent != Some(true)
        {
            return None;
        }
        let signal = self.current_or_issue_openai_cancel_signal();
        Some((snap, signal))
    }

    pub fn configure(&self, config: SemanticConfig) -> Result<SemanticStatus, AppError> {
        self.apply_config_internal(config, true)?;
        self.get_status()
    }

    /// Validates and commits a configuration. State, worker embedder and the OpenAI cancel signal
    /// are only switched after every validation and the persistence step succeeded, so a failed
    /// update leaves the previous valid configuration (and its live signal) untouched.
    fn apply_config_internal(&self, config: SemanticConfig, strict: bool) -> Result<(), AppError> {
        let _cfg = self.lock_config();
        match config.provider {
            SemanticProvider::Off => {
                self.storage.write(|conn| {
                    set_active_model(conn, None)?;
                    persist_config_tx(conn, &config)
                })?;
                self.cancel_inflight_openai();
                if let Ok(mut g) = self.state.write() {
                    g.config = config;
                    g.model_id = None;
                    g.embedder = None;
                    g.last_error = None;
                }
                self.worker.set_embedder(None);
                Ok(())
            }
            SemanticProvider::Onnx => {
                let tier = config.onnx_tier.unwrap_or(ModelTier::Fast);
                let normalized_cfg = SemanticConfig {
                    provider: SemanticProvider::Onnx,
                    onnx_tier: Some(tier),
                    base_url: None,
                    model: None,
                    cloud_consent: None,
                };
                let model_spec = self.manifest.model_for_tier(tier)?.clone();
                let model_id = model_spec.model_id();
                let pkg_status = inspect_package_status(&self.models_root, &model_spec);

                let (embedder_opt, last_error): (Option<Arc<dyn Embedder>>, Option<String>) =
                    if pkg_status.state == ModelPackageState::Installed {
                        let dir = installed_model_dir(&self.models_root, tier);
                        match OnnxEmbedder::load_from_dir(&dir, model_spec.to_onnx_config()) {
                            Ok(emb) => (Some(Arc::new(emb)), None),
                            Err(err) => {
                                if strict {
                                    // Still persist only if valid; invalid package fails loudly.
                                    (None, Some(err.message))
                                } else {
                                    (None, Some(err.message))
                                }
                            }
                        }
                    } else {
                        (None, None)
                    };

                self.storage.write(|conn| {
                    upsert_model(
                        conn,
                        &UpsertModelInput {
                            model_id: model_id.clone(),
                            kind: "onnx".to_string(),
                            tier: Some(tier_str(tier).to_string()),
                            display_name: model_spec.display_name.clone(),
                            dim: model_spec.dim as i32,
                            schema_version: model_spec.schema_version as i32,
                            config_json: serde_json::json!({
                                "tier": tier_str(tier),
                                "revision": model_spec.revision,
                            })
                            .to_string(),
                            is_active: true,
                        },
                    )?;
                    persist_config_tx(conn, &normalized_cfg)
                })?;

                self.cancel_inflight_openai();
                if let Ok(mut g) = self.state.write() {
                    g.config = normalized_cfg;
                    g.model_id = Some(model_id);
                    g.embedder = embedder_opt.clone();
                    g.last_error = last_error;
                }
                self.worker.set_embedder(embedder_opt);
                Ok(())
            }
            SemanticProvider::Ollama => {
                let model_name = config.model.as_deref().unwrap_or("").trim();
                let ollama_cfg = OllamaConfig::new(
                    config.base_url.as_deref(),
                    model_name,
                    None,
                    DEFAULT_EMBED_SCHEMA_VERSION,
                )?;
                let normalized_cfg = SemanticConfig {
                    provider: SemanticProvider::Ollama,
                    onnx_tier: None,
                    base_url: Some(ollama_cfg.base_url.clone()),
                    model: Some(ollama_cfg.model.clone()),
                    cloud_consent: None,
                };
                let existing_dim = self.lookup_existing_dim(&compute_model_id(
                    SemanticProvider::Ollama,
                    &ollama_cfg.model,
                    &short_config_digest(&[&ollama_cfg.base_url]),
                    DEFAULT_EMBED_SCHEMA_VERSION,
                ))?;
                let mut cfg_with_dim = ollama_cfg.clone();
                cfg_with_dim.expected_dim = existing_dim;

                let embedder = Arc::new(OllamaEmbedder::new(cfg_with_dim)?);
                let spec = embedder.model().clone();

                self.storage.write(|conn| {
                    upsert_model(
                        conn,
                        &UpsertModelInput {
                            model_id: spec.model_id.clone(),
                            kind: "ollama".to_string(),
                            tier: None,
                            display_name: spec.display_name.clone(),
                            dim: spec.dim as i32,
                            schema_version: spec.schema_version as i32,
                            config_json: serde_json::json!({
                                "baseUrl": ollama_cfg.base_url,
                                "model": ollama_cfg.model,
                            })
                            .to_string(),
                            is_active: true,
                        },
                    )?;
                    persist_config_tx(conn, &normalized_cfg)
                })?;

                let dyn_emb: Arc<dyn Embedder> = embedder;
                self.cancel_inflight_openai();
                if let Ok(mut g) = self.state.write() {
                    g.config = normalized_cfg;
                    g.model_id = Some(spec.model_id);
                    g.embedder = Some(Arc::clone(&dyn_emb));
                    g.last_error = None;
                }
                self.worker.set_embedder(Some(dyn_emb));
                Ok(())
            }
            SemanticProvider::Openai => {
                let consent = config.cloud_consent.unwrap_or(false);
                if !consent {
                    let prev = self.runtime_snapshot().config;
                    // Allow revoking consent on an already-selected OpenAI configuration without strict rejection.
                    if prev.provider == SemanticProvider::Openai {
                        let revoked_cfg = SemanticConfig {
                            provider: SemanticProvider::Openai,
                            onnx_tier: None,
                            base_url: config
                                .base_url
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .or(prev.base_url),
                            model: config
                                .model
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                                .or(prev.model),
                            cloud_consent: Some(false),
                        };
                        self.storage.write(|conn| {
                            set_active_model(conn, None)?;
                            persist_config_tx(conn, &revoked_cfg)
                        })?;
                        self.cancel_inflight_openai();
                        if let Ok(mut g) = self.state.write() {
                            g.config = revoked_cfg;
                            g.model_id = None;
                            g.embedder = None;
                            g.last_error = None;
                        }
                        self.worker.set_embedder(None);
                        return Ok(());
                    }
                    if strict {
                        return Err(AppError::new(
                            ErrorCode::ConsentRequired,
                            "Cloud consent is required before enabling OpenAI-compatible embeddings",
                        ));
                    }
                    return Ok(());
                }

                // Verify OS keyring is available and never store secret in DB or config_json.
                let _ = self.keystore.has_api_key()?;

                let model_name = config.model.as_deref().unwrap_or("").trim();
                let openai_cfg = OpenAiConfig::new(
                    config.base_url.as_deref(),
                    model_name,
                    consent,
                    None,
                    DEFAULT_EMBED_SCHEMA_VERSION,
                )?;
                let normalized_cfg = SemanticConfig {
                    provider: SemanticProvider::Openai,
                    onnx_tier: None,
                    base_url: Some(openai_cfg.base_url.clone()),
                    model: Some(openai_cfg.model.clone()),
                    cloud_consent: Some(true),
                };

                let model_id = compute_model_id(
                    SemanticProvider::Openai,
                    &openai_cfg.model,
                    &short_config_digest(&[&openai_cfg.base_url]),
                    DEFAULT_EMBED_SCHEMA_VERSION,
                );
                let existing_dim = self.lookup_existing_dim(&model_id)?;
                let mut cfg_with_dim = openai_cfg.clone();
                cfg_with_dim.expected_dim = existing_dim;

                // Not registered yet: the live signal is swapped only after persistence succeeded.
                let cancel_signal = OpenAiCancelSignal::new();
                let embedder = Arc::new(OpenAiEmbedder::with_cancel_signal(
                    cfg_with_dim,
                    Arc::clone(&self.keystore),
                    cancel_signal.clone(),
                )?);
                let spec = embedder.model().clone();

                self.storage.write(|conn| {
                    upsert_model(
                        conn,
                        &UpsertModelInput {
                            model_id: spec.model_id.clone(),
                            kind: "openai".to_string(),
                            tier: None,
                            display_name: spec.display_name.clone(),
                            dim: spec.dim as i32,
                            schema_version: spec.schema_version as i32,
                            // Never persist secrets in config_json.
                            config_json: serde_json::json!({
                                "baseUrl": openai_cfg.base_url,
                                "model": openai_cfg.model,
                                "cloudConsent": true,
                            })
                            .to_string(),
                            is_active: true,
                        },
                    )?;
                    persist_config_tx(conn, &normalized_cfg)
                })?;

                let dyn_emb: Arc<dyn Embedder> = embedder;
                let prev_signal = self.install_openai_cancel_signal(cancel_signal);
                if let Ok(mut g) = self.state.write() {
                    g.config = normalized_cfg;
                    g.model_id = Some(spec.model_id);
                    g.embedder = Some(Arc::clone(&dyn_emb));
                    g.last_error = None;
                }
                self.worker.set_embedder(Some(dyn_emb));
                if let Some(prev) = prev_signal {
                    prev.cancel();
                }
                Ok(())
            }
        }
    }

    fn lookup_existing_dim(&self, model_id: &str) -> Result<Option<usize>, AppError> {
        self.storage.read(|conn| {
            let active = crate::storage::model_registry::list_models(conn)?;
            Ok(active
                .into_iter()
                .find(|m| m.model_id == model_id && m.dim > 0)
                .map(|m| m.dim as usize))
        })
    }

    pub fn set_api_key(&self, secret: &str) -> Result<(), AppError> {
        self.keystore.set_api_key(secret)?;
        // If OpenAI is configured, rebuild/notify worker so it resumes cleanly.
        let cfg = self.runtime_snapshot().config;
        if cfg.provider == SemanticProvider::Openai && cfg.cloud_consent == Some(true) {
            let _ = self.apply_config_internal(cfg, false);
        }
        Ok(())
    }

    pub fn clear_api_key(&self) -> Result<(), AppError> {
        let _cfg_guard = self.lock_config();
        self.keystore.clear_api_key()?;
        let cfg = self.runtime_snapshot().config;
        if cfg.provider == SemanticProvider::Openai {
            // Immediately stop outgoing OpenAI work when key is cleared.
            self.cancel_inflight_openai();
            if let Ok(mut g) = self.state.write() {
                g.embedder = None;
                g.last_error = Some("API key cleared".to_string());
            }
            self.worker.set_embedder(None);
        }
        Ok(())
    }

    pub fn download_model(
        &self,
        tier: ModelTier,
        source: ModelDownloadSource,
    ) -> Result<DownloadOutcome, AppError> {
        let _guard = self.download_lock.try_lock().map_err(|_| {
            AppError::new(
                ErrorCode::Busy,
                "Another model download is already in progress",
            )
        })?;

        self.download_cancel.store(false, Ordering::SeqCst);
        self.download_active.store(true, Ordering::SeqCst);
        let _active_reset = ResetBoolOnDrop(&self.download_active);
        let model_spec = self.manifest.model_for_tier(tier)?.clone();
        let sink: &dyn DownloadProgressSink = self.sink.as_ref();

        let result = download_and_install_model_with_notify(
            &self.models_root,
            &model_spec,
            source,
            &self.download_config,
            &self.download_cancel,
            Some(Arc::clone(&self.download_cancel_notify)),
            sink,
        );

        let outcome = result?;

        // If ONNX is currently configured for this tier, activate it immediately.
        let cfg = self.runtime_snapshot().config;
        if cfg.provider == SemanticProvider::Onnx
            && cfg.onnx_tier.unwrap_or(ModelTier::Fast) == tier
        {
            let _ = self.apply_config_internal(cfg, false);
        }

        Ok(outcome)
    }

    pub fn cancel_model_download(&self) -> Result<(), AppError> {
        self.download_cancel.store(true, Ordering::SeqCst);
        self.download_cancel_notify.notify_waiters();
        Ok(())
    }

    pub fn test_connection(&self) -> Result<SemanticConnectionTestResult, AppError> {
        let snap = self.runtime_snapshot();
        match snap.config.provider {
            SemanticProvider::Off => Ok(SemanticConnectionTestResult {
                ok: false,
                dim: None,
                latency_ms: Some(0),
                error: Some("Semantic provider is off".to_string()),
            }),
            SemanticProvider::Onnx => {
                let started = std::time::Instant::now();
                let tier = snap.config.onnx_tier.unwrap_or(ModelTier::Fast);
                let model_spec = self.manifest.model_for_tier(tier)?;
                let status = inspect_package_status(&self.models_root, model_spec);
                if status.state != ModelPackageState::Installed {
                    return Ok(SemanticConnectionTestResult {
                        ok: false,
                        dim: None,
                        latency_ms: Some(started.elapsed().as_millis() as u64),
                        error: Some("ONNX model package is not installed".to_string()),
                    });
                }
                if let Some(emb) = snap.embedder {
                    Ok(SemanticConnectionTestResult {
                        ok: true,
                        dim: Some(emb.model().dim as u32),
                        latency_ms: Some(started.elapsed().as_millis() as u64),
                        error: None,
                    })
                } else {
                    Ok(SemanticConnectionTestResult {
                        ok: false,
                        dim: None,
                        latency_ms: Some(started.elapsed().as_millis() as u64),
                        error: snap
                            .last_error
                            .or_else(|| Some("ONNX model failed to load".to_string())),
                    })
                }
            }
            SemanticProvider::Ollama => {
                let model = snap.config.model.as_deref().unwrap_or("");
                let client =
                    OllamaEmbedder::from_raw(snap.config.base_url.as_deref(), model, None)?;
                let res = client.test_connection();
                if res.ok {
                    if let Some(dim) = res.dim {
                        self.update_discovered_dim(snap.model_id.as_deref(), dim as usize);
                    }
                }
                Ok(res)
            }
            SemanticProvider::Openai => {
                // Consent + provider are re-validated under the config lock and the probe is bound to
                // the current generation's signal, so a revocation can never be outrun by a probe.
                let Some((snap, cancel_signal)) = self.begin_openai_probe() else {
                    return Ok(SemanticConnectionTestResult {
                        ok: false,
                        dim: None,
                        latency_ms: Some(0),
                        error: Some("Cloud consent is required".to_string()),
                    });
                };
                let model = snap.config.model.as_deref().unwrap_or("");
                let client = OpenAiEmbedder::from_raw_with_cancel(
                    snap.config.base_url.as_deref(),
                    model,
                    true,
                    None,
                    Arc::clone(&self.keystore),
                    cancel_signal,
                )?;
                let res = client.test_connection();
                if res.ok {
                    if let Some(dim) = res.dim {
                        self.update_discovered_dim(snap.model_id.as_deref(), dim as usize);
                    }
                }
                Ok(res)
            }
        }
    }

    fn update_discovered_dim(&self, model_id: Option<&str>, dim: usize) {
        let Some(mid) = model_id else {
            return;
        };
        let _ = self.storage.write(|conn| {
            conn.execute(
                "UPDATE model_registry SET dim = ?2 WHERE model_id = ?1",
                rusqlite::params![mid, dim as i32],
            )?;
            Ok(())
        });
    }

    pub fn notify_library_changed(&self) {
        self.worker.notify_work();
    }

    pub fn shutdown(&self) {
        self.cancel_inflight_openai();
        self.download_cancel.store(true, Ordering::SeqCst);
        self.download_cancel_notify.notify_waiters();
        self.worker.shutdown();
    }
}

struct ResetBoolOnDrop<'a>(&'a AtomicBool);

impl Drop for ResetBoolOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn load_persisted_config(storage: &Storage) -> Result<Option<SemanticConfig>, AppError> {
    let raw = storage.read(|conn| get_setting(conn, KEY_SEMANTIC_CONFIG))?;
    match raw {
        Some(json) => {
            let parsed: PersistedSemanticConfig = serde_json::from_str(&json)?;
            Ok(Some(parsed.into()))
        }
        None => Ok(None),
    }
}

fn persist_config_tx(conn: &rusqlite::Connection, config: &SemanticConfig) -> Result<(), AppError> {
    let persisted = PersistedSemanticConfig::from(config);
    let json = serde_json::to_string(&persisted)?;
    set_setting(conn, KEY_SEMANTIC_CONFIG, &json)
}

fn fs_ensure_dir(dir: &Path) -> Result<(), AppError> {
    std::fs::create_dir_all(dir)?;
    Ok(())
}

fn provider_str(provider: SemanticProvider) -> &'static str {
    match provider {
        SemanticProvider::Off => "off",
        SemanticProvider::Onnx => "onnx",
        SemanticProvider::Ollama => "ollama",
        SemanticProvider::Openai => "openai",
    }
}

fn tier_str(tier: ModelTier) -> &'static str {
    match tier {
        ModelTier::Fast => "fast",
        ModelTier::Precise => "precise",
    }
}
