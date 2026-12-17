use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::{CONTENT_RANGE, ETAG, IF_RANGE, RANGE, RETRY_AFTER};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use crate::dto::{ModelDownloadProgressEvent, ModelDownloadSource, ModelDownloadState, ModelTier};
use crate::error::{AppError, ErrorCode};
use crate::semantic::manifest::{
    backup_model_dir, compute_file_sha256, installed_model_dir, staging_model_dir,
    ManifestModelSpec, MirrorUrls, ModelFileSpec, VERIFIED_MARKER_FILE,
};
use crate::semantic::onnx::OnnxEmbedder;

pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const DEFAULT_STALL_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_RETRY_BACKOFFS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

#[derive(Debug, Clone)]
pub struct DownloadConfig {
    pub connect_timeout: Duration,
    pub stall_timeout: Duration,
    pub retry_backoffs: Vec<Duration>,
    /// Optional trial-load verification callback (defaults to `OnnxEmbedder::load_from_dir`).
    pub skip_ort_trial_load_for_unit_test: bool,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            stall_timeout: DEFAULT_STALL_TIMEOUT,
            retry_backoffs: DEFAULT_RETRY_BACKOFFS.to_vec(),
            skip_ort_trial_load_for_unit_test: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct PartMeta {
    etag: Option<String>,
}

pub trait DownloadProgressSink: Send + Sync {
    fn on_progress(&self, event: ModelDownloadProgressEvent);
}

#[derive(Default)]
pub struct NoopDownloadSink;

impl DownloadProgressSink for NoopDownloadSink {
    fn on_progress(&self, _event: ModelDownloadProgressEvent) {}
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub tier: ModelTier,
    pub model_dir: PathBuf,
    pub source_used: ModelDownloadSource,
    pub total_bytes: u64,
    pub resumed_bytes: u64,
}

/// Downloads, SHA-256 verifies, trial-loads, and atomically publishes a model package.
pub fn download_and_install_model(
    models_root: &Path,
    model: &ManifestModelSpec,
    source: ModelDownloadSource,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    sink: &dyn DownloadProgressSink,
) -> Result<DownloadOutcome, AppError> {
    download_and_install_model_with_notify(models_root, model, source, config, cancel, None, sink)
}

/// Same as `download_and_install_model`, with an optional `Notify` for immediate cancellation wakeup.
pub fn download_and_install_model_with_notify(
    models_root: &Path,
    model: &ManifestModelSpec,
    source: ModelDownloadSource,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<Arc<Notify>>,
    sink: &dyn DownloadProgressSink,
) -> Result<DownloadOutcome, AppError> {
    if tokio::runtime::Handle::try_current().is_ok() {
        let models_root = models_root.to_path_buf();
        let model = model.clone();
        let config = config.clone();
        let cancel = Arc::clone(cancel);
        return std::thread::scope(|s| {
            s.spawn(|| {
                download_and_install_sync(
                    &models_root,
                    &model,
                    source,
                    &config,
                    &cancel,
                    cancel_notify.as_deref(),
                    sink,
                )
            })
            .join()
            .map_err(|_| AppError::internal("Model download thread panicked"))?
        });
    }
    download_and_install_sync(
        models_root,
        model,
        source,
        config,
        cancel,
        cancel_notify.as_deref(),
        sink,
    )
}

fn download_and_install_sync(
    models_root: &Path,
    model: &ManifestModelSpec,
    source: ModelDownloadSource,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
    sink: &dyn DownloadProgressSink,
) -> Result<DownloadOutcome, AppError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| AppError::internal(format!("Failed to build download runtime: {e}")))?;

    rt.block_on(download_and_install_async(
        models_root,
        model,
        source,
        config,
        cancel,
        cancel_notify,
        sink,
    ))
}

async fn download_and_install_async(
    models_root: &Path,
    model: &ManifestModelSpec,
    source: ModelDownloadSource,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
    sink: &dyn DownloadProgressSink,
) -> Result<DownloadOutcome, AppError> {
    let total_bytes = model.total_bytes();
    let staging_dir = staging_model_dir(models_root, model.tier);
    fs::create_dir_all(&staging_dir)?;

    let client = reqwest::Client::builder()
        .connect_timeout(config.connect_timeout)
        .read_timeout(config.stall_timeout)
        .build()
        .map_err(|e| AppError::internal(format!("Failed to build download HTTP client: {e}")))?;

    let sources = MirrorUrls::candidate_sources(source);
    let mut last_err: Option<AppError> = None;

    for candidate_source in sources {
        if cancel.load(Ordering::SeqCst) {
            sink.on_progress(ModelDownloadProgressEvent {
                tier: model.tier,
                downloaded: current_staging_bytes(&staging_dir, model),
                total: total_bytes,
                source: candidate_source,
                state: ModelDownloadState::Failed,
            });
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Model download cancelled",
            ));
        }

        match try_download_from_source(
            &client,
            &staging_dir,
            model,
            candidate_source,
            total_bytes,
            config,
            cancel,
            cancel_notify,
            sink,
        )
        .await
        {
            Ok(resumed_bytes) => {
                if cancel.load(Ordering::SeqCst) {
                    sink.on_progress(ModelDownloadProgressEvent {
                        tier: model.tier,
                        downloaded: current_staging_bytes(&staging_dir, model),
                        total: total_bytes,
                        source: candidate_source,
                        state: ModelDownloadState::Failed,
                    });
                    return Err(AppError::new(
                        ErrorCode::Cancelled,
                        "Model download cancelled",
                    ));
                }

                sink.on_progress(ModelDownloadProgressEvent {
                    tier: model.tier,
                    downloaded: total_bytes,
                    total: total_bytes,
                    source: candidate_source,
                    state: ModelDownloadState::Verifying,
                });

                if let Err(err) = verify_and_trial_load(&staging_dir, model, config) {
                    sink.on_progress(ModelDownloadProgressEvent {
                        tier: model.tier,
                        downloaded: total_bytes,
                        total: total_bytes,
                        source: candidate_source,
                        state: ModelDownloadState::Failed,
                    });
                    return Err(err);
                }

                if cancel.load(Ordering::SeqCst) {
                    sink.on_progress(ModelDownloadProgressEvent {
                        tier: model.tier,
                        downloaded: total_bytes,
                        total: total_bytes,
                        source: candidate_source,
                        state: ModelDownloadState::Failed,
                    });
                    return Err(AppError::new(
                        ErrorCode::Cancelled,
                        "Model download cancelled",
                    ));
                }

                // Write verified digest marker before atomic directory publish.
                fs::write(
                    staging_dir.join(VERIFIED_MARKER_FILE),
                    model.package_digest(),
                )?;

                let target_dir = installed_model_dir(models_root, model.tier);
                let backup_dir = backup_model_dir(models_root, model.tier);
                atomic_publish_dir(&staging_dir, &target_dir, &backup_dir)?;

                sink.on_progress(ModelDownloadProgressEvent {
                    tier: model.tier,
                    downloaded: total_bytes,
                    total: total_bytes,
                    source: candidate_source,
                    state: ModelDownloadState::Done,
                });

                return Ok(DownloadOutcome {
                    tier: model.tier,
                    model_dir: target_dir,
                    source_used: candidate_source,
                    total_bytes,
                    resumed_bytes,
                });
            }
            Err(err) => {
                if err.code == ErrorCode::Cancelled || err.code == ErrorCode::DiskFull {
                    sink.on_progress(ModelDownloadProgressEvent {
                        tier: model.tier,
                        downloaded: current_staging_bytes(&staging_dir, model),
                        total: total_bytes,
                        source: candidate_source,
                        state: ModelDownloadState::Failed,
                    });
                    return Err(err);
                }
                last_err = Some(err);
            }
        }
    }

    let final_err = last_err.unwrap_or_else(|| {
        AppError::new(
            ErrorCode::ModelDownloadFailed,
            "All model download mirrors failed",
        )
    });
    sink.on_progress(ModelDownloadProgressEvent {
        tier: model.tier,
        downloaded: current_staging_bytes(&staging_dir, model),
        total: total_bytes,
        source,
        state: ModelDownloadState::Failed,
    });
    Err(final_err)
}

#[allow(clippy::too_many_arguments)]
async fn try_download_from_source(
    client: &reqwest::Client,
    staging_dir: &Path,
    model: &ManifestModelSpec,
    source: ModelDownloadSource,
    total_bytes: u64,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
    sink: &dyn DownloadProgressSink,
) -> Result<u64, AppError> {
    let mut completed_prefix_bytes = 0u64;
    let mut total_resumed = 0u64;

    for file_spec in &model.files {
        let final_path = staging_dir.join(&file_spec.local_name);
        if final_path.is_file() {
            if let Ok(meta) = fs::metadata(&final_path) {
                if meta.len() == file_spec.size
                    && compute_file_sha256(&final_path).is_ok_and(|h| h == file_spec.sha256)
                {
                    completed_prefix_bytes += file_spec.size;
                    continue;
                }
            }
            let _ = fs::remove_file(&final_path);
        }

        let url = file_spec.mirrors.url_for(source).ok_or_else(|| {
            AppError::internal("Candidate mirror source must resolve to concrete URL")
        })?;

        let resumed = download_single_file_with_retries(
            client,
            staging_dir,
            file_spec,
            url,
            model.tier,
            source,
            completed_prefix_bytes,
            total_bytes,
            config,
            cancel,
            cancel_notify,
            sink,
        )
        .await?;
        total_resumed += resumed;
        completed_prefix_bytes += file_spec.size;
    }

    Ok(total_resumed)
}

#[allow(clippy::too_many_arguments)]
async fn download_single_file_with_retries(
    client: &reqwest::Client,
    staging_dir: &Path,
    file_spec: &ModelFileSpec,
    url: &str,
    tier: ModelTier,
    source: ModelDownloadSource,
    completed_prefix_bytes: u64,
    total_package_bytes: u64,
    config: &DownloadConfig,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
    sink: &dyn DownloadProgressSink,
) -> Result<u64, AppError> {
    let max_attempts = config.retry_backoffs.len() + 1;
    let mut last_err: Option<AppError> = None;

    for attempt in 0..max_attempts {
        if cancel.load(Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Model download cancelled",
            ));
        }

        match download_single_file_once(
            client,
            staging_dir,
            file_spec,
            url,
            tier,
            source,
            completed_prefix_bytes,
            total_package_bytes,
            config.stall_timeout,
            cancel,
            cancel_notify,
            sink,
        )
        .await
        {
            Ok((resumed, retry_after)) => {
                let _ = retry_after;
                return Ok(resumed);
            }
            Err((err, retry_after)) => {
                if err.code == ErrorCode::Cancelled
                    || err.code == ErrorCode::DiskFull
                    || !err.retryable
                {
                    return Err(err);
                }
                last_err = Some(err);
                if attempt + 1 < max_attempts {
                    let wait = retry_after.unwrap_or(config.retry_backoffs[attempt]);
                    sleep_with_cancel(wait, cancel, cancel_notify).await?;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        AppError::new(
            ErrorCode::ModelDownloadFailed,
            "Failed to download model file after retries",
        )
    }))
}

#[allow(clippy::too_many_arguments)]
async fn download_single_file_once(
    client: &reqwest::Client,
    staging_dir: &Path,
    file_spec: &ModelFileSpec,
    url: &str,
    tier: ModelTier,
    source: ModelDownloadSource,
    completed_prefix_bytes: u64,
    total_package_bytes: u64,
    stall_timeout: Duration,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
    sink: &dyn DownloadProgressSink,
) -> Result<(u64, Option<Duration>), (AppError, Option<Duration>)> {
    let part_path = staging_dir.join(format!("{}.part", file_spec.local_name));
    let meta_path = staging_dir.join(format!("{}.part.meta", file_spec.local_name));
    let final_path = staging_dir.join(&file_spec.local_name);

    let mut resume_offset = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if resume_offset > file_spec.size {
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(&meta_path);
        resume_offset = 0;
    }

    // If `.part` already reached expected size, verify SHA-256 directly before hitting network.
    if resume_offset == file_spec.size && file_spec.size > 0 {
        if compute_file_sha256(&part_path).is_ok_and(|h| h == file_spec.sha256) {
            let _ = fs::remove_file(&meta_path);
            fs::rename(&part_path, &final_path).map_err(|e| (AppError::from(e), None))?;
            return Ok((resume_offset, None));
        }
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(&meta_path);
        resume_offset = 0;
    }

    let part_meta: PartMeta = fs::read_to_string(&meta_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut req = client.get(url);
    if resume_offset > 0 {
        req = req.header(RANGE, format!("bytes={resume_offset}-"));
        if let Some(ref etag) = part_meta.etag {
            if !etag.trim_start().starts_with("W/") {
                req = req.header(IF_RANGE, etag.as_str());
            }
        }
    }

    let mut resp = tokio::select! {
        biased;
        _ = wait_for_cancel(cancel, cancel_notify) => {
            return Err((AppError::new(ErrorCode::Cancelled, "Model download cancelled"), None));
        }
        _ = tokio::time::sleep(stall_timeout) => {
            return Err((AppError::new(ErrorCode::Timeout, "Model download timed out waiting for response"), None));
        }
        res = req.send() => {
            res.map_err(|e| {
                let err = if e.is_timeout() {
                    AppError::new(ErrorCode::Timeout, "Model download timed out")
                } else {
                    AppError::new(ErrorCode::ModelDownloadFailed, "Model download HTTP error")
                };
                (err, None)
            })?
        }
    };

    let status = resp.status();
    let retry_after = parse_retry_after(resp.headers().get(RETRY_AFTER));
    if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
        return Err((
            AppError::new(
                ErrorCode::ModelDownloadFailed,
                format!("Model hub returned HTTP {}", status.as_u16()),
            ),
            retry_after,
        ));
    }

    if status == StatusCode::RANGE_NOT_SATISFIABLE {
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(&meta_path);
        return Err((
            AppError::new(
                ErrorCode::ModelDownloadFailed,
                "Server rejected range offset (HTTP 416)",
            ),
            None,
        ));
    }

    if !status.is_success() {
        return Err((
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("Model download failed with HTTP {}", status.as_u16()),
            ),
            None,
        ));
    }

    let response_etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let (append_mode, actual_resumed_bytes) = if status == StatusCode::PARTIAL_CONTENT {
        let start_matches = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_start)
            .is_some_and(|start| start == resume_offset);

        let etag_matches = match (&part_meta.etag, &response_etag) {
            (Some(old), Some(new)) => old == new,
            _ => true,
        };

        if resume_offset > 0 && start_matches && etag_matches {
            (true, resume_offset)
        } else {
            // Do not blindly append a mismatched 206 stream at offset 0; reset and retry cleanly.
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&meta_path);
            return Err((
                AppError::new(
                    ErrorCode::ModelDownloadFailed,
                    "206 Partial Content offset or validator mismatch",
                ),
                None,
            ));
        }
    } else {
        // 200 OK or non-206: restart from byte 0.
        (false, 0)
    };

    if let Some(etag) = response_etag {
        if let Ok(json) = serde_json::to_string(&PartMeta { etag: Some(etag) }) {
            let _ = fs::write(&meta_path, json);
        }
    } else if !append_mode {
        let _ = fs::remove_file(&meta_path);
    }

    let mut file = if append_mode {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_path)
            .map_err(|e| (AppError::from(e), None))?
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)
            .map_err(|e| (AppError::from(e), None))?
    };

    let mut written_this_file = actual_resumed_bytes;
    let mut last_progress: Option<Instant> = None;
    let mut last_data_at = tokio::time::Instant::now();

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = file.flush();
            drop(file);
            return Err((
                AppError::new(ErrorCode::Cancelled, "Model download cancelled"),
                None,
            ));
        }

        let stall_deadline = last_data_at + stall_timeout;
        let chunk_opt = tokio::select! {
            biased;
            _ = wait_for_cancel(cancel, cancel_notify) => {
                let _ = file.flush();
                drop(file);
                return Err((
                    AppError::new(ErrorCode::Cancelled, "Model download cancelled"),
                    None,
                ));
            }
            _ = tokio::time::sleep_until(stall_deadline) => {
                let _ = file.flush();
                drop(file);
                return Err((
                    AppError::new(ErrorCode::Timeout, "Model download stalled"),
                    None,
                ));
            }
            res = resp.chunk() => {
                res.map_err(|e| {
                    let app_err = if e.is_timeout() {
                        AppError::new(ErrorCode::Timeout, "Model download stalled")
                    } else {
                        AppError::new(
                            ErrorCode::ModelDownloadFailed,
                            "Model stream read interrupted",
                        )
                    };
                    (app_err, None)
                })?
            }
        };

        let Some(chunk) = chunk_opt else {
            break;
        };
        if chunk.is_empty() {
            continue;
        }
        last_data_at = tokio::time::Instant::now();

        file.write_all(&chunk)
            .map_err(|e| (AppError::from(e), None))?;
        written_this_file += chunk.len() as u64;

        if written_this_file > file_spec.size {
            drop(file);
            let _ = fs::remove_file(&part_path);
            let _ = fs::remove_file(&meta_path);
            return Err((
                AppError::new(
                    ErrorCode::ModelInvalid,
                    "Downloaded model file exceeded manifest byte size",
                ),
                None,
            ));
        }

        if last_progress.is_none_or(|t| t.elapsed() >= Duration::from_millis(80))
            || written_this_file == file_spec.size
        {
            sink.on_progress(ModelDownloadProgressEvent {
                tier,
                downloaded: completed_prefix_bytes + written_this_file,
                total: total_package_bytes,
                source,
                state: ModelDownloadState::Downloading,
            });
            last_progress = Some(Instant::now());
        }
    }

    file.flush().map_err(|e| (AppError::from(e), None))?;
    drop(file);

    if written_this_file != file_spec.size {
        return Err((
            AppError::new(
                ErrorCode::ModelDownloadFailed,
                format!(
                    "Incomplete download for {}: got {} of {} bytes",
                    file_spec.local_name, written_this_file, file_spec.size
                ),
            ),
            None,
        ));
    }

    // Never trust server headers: verify SHA-256 solely against signed manifest.
    let actual_sha = compute_file_sha256(&part_path).map_err(|e| (e, None))?;
    if !actual_sha.eq_ignore_ascii_case(&file_spec.sha256) {
        let _ = fs::remove_file(&part_path);
        let _ = fs::remove_file(&meta_path);
        return Err((
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("SHA-256 mismatch for {}", file_spec.local_name),
            ),
            None,
        ));
    }

    let _ = fs::remove_file(&meta_path);
    fs::rename(&part_path, &final_path).map_err(|e| (AppError::from(e), None))?;
    Ok((actual_resumed_bytes, None))
}

fn verify_and_trial_load(
    staging_dir: &Path,
    model: &ManifestModelSpec,
    config: &DownloadConfig,
) -> Result<(), AppError> {
    for file_spec in &model.files {
        let path = staging_dir.join(&file_spec.local_name);
        if !path.is_file() {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                format!("Missing required package file {}", file_spec.local_name),
            ));
        }
        let meta = fs::metadata(&path)?;
        if meta.len() != file_spec.size {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                format!("Size mismatch for {}", file_spec.local_name),
            ));
        }
        let actual_sha = compute_file_sha256(&path)?;
        if !actual_sha.eq_ignore_ascii_case(&file_spec.sha256) {
            return Err(AppError::new(
                ErrorCode::ModelInvalid,
                format!("Digest mismatch for {}", file_spec.local_name),
            ));
        }
    }

    if !config.skip_ort_trial_load_for_unit_test {
        let _embedder = OnnxEmbedder::load_from_dir(staging_dir, model.to_onnx_config())?;
    } else {
        // Still require valid tokenizer.json even when ORT weights are synthetic test bytes.
        let tok_path = staging_dir.join("tokenizer.json");
        tokenizers::from_file(&tok_path).map_err(|e| {
            AppError::new(
                ErrorCode::ModelInvalid,
                format!("Failed to trial-load tokenizer.json: {e}"),
            )
        })?;
    }

    Ok(())
}

fn atomic_publish_dir(
    staging_dir: &Path,
    target_dir: &Path,
    backup_dir: &Path,
) -> Result<(), AppError> {
    if let Some(parent) = target_dir.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(parent) = backup_dir.parent() {
        fs::create_dir_all(parent)?;
    }
    if backup_dir.exists() {
        fs::remove_dir_all(backup_dir)?;
    }

    let had_existing = target_dir.exists();
    if had_existing {
        fs::rename(target_dir, backup_dir)?;
    }

    if let Err(err) = fs::rename(staging_dir, target_dir) {
        if had_existing && backup_dir.exists() {
            let _ = fs::rename(backup_dir, target_dir);
        }
        return Err(AppError::from(err));
    }

    if backup_dir.exists() {
        let _ = fs::remove_dir_all(backup_dir);
    }
    Ok(())
}

fn current_staging_bytes(staging_dir: &Path, model: &ManifestModelSpec) -> u64 {
    let mut sum = 0u64;
    for f in &model.files {
        if let Ok(m) = fs::metadata(staging_dir.join(&f.local_name)) {
            sum += m.len();
        } else if let Ok(m) = fs::metadata(staging_dir.join(format!("{}.part", f.local_name))) {
            sum += m.len();
        }
    }
    sum
}

pub fn parse_content_range_start(header_val: &str) -> Option<u64> {
    let trimmed = header_val.trim();
    let rest = trimmed.strip_prefix("bytes ")?;
    let (range_part, _total) = rest.split_once('/')?;
    let (start_str, _end_str) = range_part.split_once('-')?;
    start_str.trim().parse::<u64>().ok()
}

fn parse_retry_after(header: Option<&reqwest::header::HeaderValue>) -> Option<Duration> {
    let raw = header?.to_str().ok()?.trim();
    let secs = raw.parse::<u64>().ok()?;
    Some(Duration::from_secs(secs.min(60)))
}

async fn wait_for_cancel(cancel: &AtomicBool, notify: Option<&Notify>) {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        if let Some(n) = notify {
            tokio::select! {
                _ = n.notified() => {},
                _ = tokio::time::sleep(Duration::from_millis(50)) => {},
            }
        } else {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

async fn sleep_with_cancel(
    duration: Duration,
    cancel: &Arc<AtomicBool>,
    cancel_notify: Option<&Notify>,
) -> Result<(), AppError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Model download cancelled",
        ));
    }
    tokio::select! {
        biased;
        _ = wait_for_cancel(cancel, cancel_notify) => Err(AppError::new(
            ErrorCode::Cancelled,
            "Model download cancelled",
        )),
        _ = tokio::time::sleep(duration) => Ok(()),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
