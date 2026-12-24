use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::dto::{
    AppNotificationEvent, ModelTier, NotificationLevel, SemanticConfig, SemanticProgressEvent,
    SemanticProvider,
};
use crate::error::{AppError, ErrorCode};
use crate::semantic::vector::{
    fetch_pending_embed_topics, write_embeddings_batch_if_fresh, VectorWriteItem,
    PRECISE_ADVISORY_MAX_TOPICS,
};
use crate::semantic::{provider_str, tier_str, Embedder, Purpose};
use crate::storage::embeddings::{count_vector_coverage, delete_inactive_model_embeddings};
use crate::storage::model_registry::{upsert_model, UpsertModelInput};
use crate::storage::Storage;

pub const WORKER_BATCH_SIZE: usize = 16;
pub const CIRCUIT_BREAKER_THRESHOLD: u32 = 3;
pub const DEFAULT_CIRCUIT_COOLDOWN: Duration = Duration::from_secs(60);

pub trait SemanticEventSink: Send + Sync + 'static {
    fn emit_semantic_progress(&self, event: SemanticProgressEvent);
    fn emit_app_notification(&self, event: AppNotificationEvent);
}

#[derive(Default)]
pub struct NoopSemanticSink;

impl SemanticEventSink for NoopSemanticSink {
    fn emit_semantic_progress(&self, _event: SemanticProgressEvent) {}
    fn emit_app_notification(&self, _event: AppNotificationEvent) {}
}

/// Coordinates interactive search preemption so background vector backfill yields
/// whenever a user search query is in flight.
#[derive(Debug, Default, Clone)]
pub struct QueryActivityGate {
    active_queries: Arc<AtomicUsize>,
    pair: Arc<(Mutex<()>, Condvar)>,
}

impl QueryActivityGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enter(&self) -> QueryActivityGuard {
        self.active_queries.fetch_add(1, Ordering::SeqCst);
        QueryActivityGuard {
            active_queries: Arc::clone(&self.active_queries),
            pair: Arc::clone(&self.pair),
        }
    }

    pub fn active_count(&self) -> usize {
        self.active_queries.load(Ordering::SeqCst)
    }

    pub fn wait_while_active(&self, stop_flag: &AtomicBool, max_wait: Duration) -> bool {
        let deadline = Instant::now() + max_wait;
        let (lock, cvar) = &*self.pair;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        while self.active_queries.load(Ordering::SeqCst) > 0 {
            if stop_flag.load(Ordering::SeqCst) {
                return false;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (g, _) = match cvar.wait_timeout(guard, remaining.min(Duration::from_millis(50))) {
                Ok(res) => res,
                Err(_) => return false,
            };
            guard = g;
        }
        true
    }
}

pub struct QueryActivityGuard {
    active_queries: Arc<AtomicUsize>,
    pair: Arc<(Mutex<()>, Condvar)>,
}

impl Drop for QueryActivityGuard {
    fn drop(&mut self) {
        if self.active_queries.fetch_sub(1, Ordering::SeqCst) == 1 {
            let (_lock, cvar) = &*self.pair;
            cvar.notify_all();
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub batch_size: usize,
    pub circuit_threshold: u32,
    pub circuit_cooldown: Duration,
    pub idle_poll_interval: Duration,
    pub yield_wait: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            batch_size: WORKER_BATCH_SIZE,
            circuit_threshold: CIRCUIT_BREAKER_THRESHOLD,
            circuit_cooldown: DEFAULT_CIRCUIT_COOLDOWN,
            idle_poll_interval: Duration::from_secs(2),
            yield_wait: Duration::from_millis(250),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct WorkerSnapshot {
    pub last_error: Option<String>,
    pub consecutive_transient_failures: u32,
    pub circuit_open_until: Option<Instant>,
    pub paused_fatal: bool,
    pub batches_processed: u64,
    pub vectors_committed: u64,
}

#[derive(Clone)]
struct ActiveEmbedderSlot {
    embedder: Option<Arc<dyn Embedder>>,
    generation: u64,
    advised_precise_limit: bool,
}

pub struct SemanticWorker {
    storage: Storage,
    config: WorkerConfig,
    sink: Arc<dyn SemanticEventSink>,
    query_gate: QueryActivityGate,
    slot: Arc<Mutex<ActiveEmbedderSlot>>,
    wake: Arc<(Mutex<u64>, Condvar)>,
    snapshot: Arc<Mutex<WorkerSnapshot>>,
    stop_flag: Arc<AtomicBool>,
    worker_wakeups: Arc<AtomicU64>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl SemanticWorker {
    pub fn start(
        storage: Storage,
        config: WorkerConfig,
        query_gate: QueryActivityGate,
        sink: Arc<dyn SemanticEventSink>,
    ) -> Self {
        let slot = Arc::new(Mutex::new(ActiveEmbedderSlot {
            embedder: None,
            generation: 0,
            advised_precise_limit: false,
        }));
        let wake = Arc::new((Mutex::new(0u64), Condvar::new()));
        let snapshot = Arc::new(Mutex::new(WorkerSnapshot::default()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_wakeups = Arc::new(AtomicU64::new(0));

        let handle = Self::spawn_loop(
            storage.clone(),
            config.clone(),
            query_gate.clone(),
            Arc::clone(&sink),
            Arc::clone(&slot),
            Arc::clone(&wake),
            Arc::clone(&snapshot),
            Arc::clone(&stop_flag),
            Arc::clone(&worker_wakeups),
        );

        Self {
            storage,
            config,
            sink,
            query_gate,
            slot,
            wake,
            snapshot,
            stop_flag,
            worker_wakeups,
            handle: Mutex::new(Some(handle)),
        }
    }

    pub fn worker_wakeups_for_test(&self) -> u64 {
        self.worker_wakeups.load(Ordering::Relaxed)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_loop(
        storage: Storage,
        config: WorkerConfig,
        query_gate: QueryActivityGate,
        sink: Arc<dyn SemanticEventSink>,
        slot: Arc<Mutex<ActiveEmbedderSlot>>,
        wake: Arc<(Mutex<u64>, Condvar)>,
        snapshot: Arc<Mutex<WorkerSnapshot>>,
        stop_flag: Arc<AtomicBool>,
        worker_wakeups: Arc<AtomicU64>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            let mut last_seen_wake = 0u64;
            let mut last_generation = 0u64;

            while !stop_flag.load(Ordering::SeqCst) {
                worker_wakeups.fetch_add(1, Ordering::Relaxed);
                let (maybe_embedder, current_gen, advised_precise) = match slot.lock() {
                    Ok(g) => (g.embedder.clone(), g.generation, g.advised_precise_limit),
                    Err(_) => break,
                };

                if current_gen != last_generation {
                    last_generation = current_gen;
                    if let Ok(mut snap) = snapshot.lock() {
                        snap.consecutive_transient_failures = 0;
                        snap.circuit_open_until = None;
                        snap.paused_fatal = false;
                        snap.last_error = None;
                    }
                }

                let Some(embedder) = maybe_embedder else {
                    // Semantic is Off: park indefinitely with zero idle CPU wakeups until notified.
                    last_seen_wake = wait_for_wake_indefinite(&wake, last_seen_wake);
                    continue;
                };

                enum PauseWait {
                    Ready,
                    Fatal,
                    Cooldown(Duration),
                }

                let pause_wait = match snapshot.lock() {
                    Ok(mut snap) => {
                        if snap.paused_fatal {
                            PauseWait::Fatal
                        } else if let Some(until) = snap.circuit_open_until {
                            let rem = until.saturating_duration_since(Instant::now());
                            if !rem.is_zero() {
                                PauseWait::Cooldown(rem)
                            } else {
                                snap.circuit_open_until = None;
                                PauseWait::Ready
                            }
                        } else {
                            PauseWait::Ready
                        }
                    }
                    Err(_) => break,
                };

                match pause_wait {
                    PauseWait::Fatal => {
                        last_seen_wake = wait_for_wake_indefinite(&wake, last_seen_wake);
                        continue;
                    }
                    PauseWait::Cooldown(rem) => {
                        last_seen_wake = wait_for_wake(&wake, last_seen_wake, rem);
                        continue;
                    }
                    PauseWait::Ready => {}
                }

                // Yield to any active interactive search query.
                if !query_gate.wait_while_active(&stop_flag, config.yield_wait) {
                    continue;
                }

                match Self::process_one_batch(
                    &storage,
                    &config,
                    &query_gate,
                    &sink,
                    &slot,
                    &snapshot,
                    &stop_flag,
                    embedder.as_ref(),
                    current_gen,
                    advised_precise,
                ) {
                    BatchStepResult::CommittedMore => {
                        // Continue immediately to next batch unless stopped or preempted.
                    }
                    BatchStepResult::Idle
                    | BatchStepResult::Preempted
                    | BatchStepResult::Paused => {
                        last_seen_wake =
                            wait_for_wake(&wake, last_seen_wake, config.idle_poll_interval);
                    }
                }
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn process_one_batch(
        storage: &Storage,
        config: &WorkerConfig,
        query_gate: &QueryActivityGate,
        sink: &Arc<dyn SemanticEventSink>,
        slot: &Arc<Mutex<ActiveEmbedderSlot>>,
        snapshot: &Arc<Mutex<WorkerSnapshot>>,
        stop_flag: &AtomicBool,
        embedder: &dyn Embedder,
        expected_gen: u64,
        advised_precise: bool,
    ) -> BatchStepResult {
        let spec = embedder.model();
        let batch_limit = config.batch_size.clamp(1, WORKER_BATCH_SIZE);

        let pending = match storage
            .read(|conn| fetch_pending_embed_topics(conn, &spec.model_id, batch_limit))
        {
            Ok(list) => list,
            Err(err) => {
                Self::record_error(config, sink, snapshot, &err);
                return BatchStepResult::Paused;
            }
        };

        if pending.is_empty() {
            // Backfill complete: clean up vectors belonging to inactive models.
            let _ = storage.write(|conn| delete_inactive_model_embeddings(conn, &spec.model_id));
            return BatchStepResult::Idle;
        }

        // Advisory check for large corpus with precise tier (`design.md §0④`).
        if !advised_precise
            && spec.provider == SemanticProvider::Onnx
            && spec.tier == Some(ModelTier::Precise)
        {
            if let Ok((_, eligible)) =
                storage.read(|conn| count_vector_coverage(conn, Some(&spec.model_id)))
            {
                if eligible > PRECISE_ADVISORY_MAX_TOPICS {
                    if let Ok(mut g) = slot.lock() {
                        if g.generation == expected_gen {
                            g.advised_precise_limit = true;
                        }
                    }
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code: "PRECISE_CORPUS_LARGE".to_string(),
                        message: format!(
                            "Corpus has {eligible} topics; precise tier is recommended for <= {PRECISE_ADVISORY_MAX_TOPICS} topics (consider fast tier)."
                        ),
                    });
                }
            }
        }

        // Re-check interactive query preemption right before calling the embedder.
        if query_gate.active_count() > 0 || stop_flag.load(Ordering::SeqCst) {
            return BatchStepResult::Preempted;
        }

        let texts: Vec<String> = pending.iter().map(|p| p.embed_text.clone()).collect();
        let vectors = match embedder.embed(Purpose::Document, &texts) {
            Ok(v) => v,
            Err(err) if err.code == ErrorCode::Cancelled => {
                return BatchStepResult::Preempted;
            }
            Err(err) => {
                Self::record_error(config, sink, snapshot, &err);
                return BatchStepResult::Paused;
            }
        };

        if vectors.len() != pending.len() {
            let err = AppError::new(
                ErrorCode::ProviderError,
                "Embedder returned mismatched vector count",
            );
            Self::record_error(config, sink, snapshot, &err);
            return BatchStepResult::Paused;
        }

        // Ensure configuration did not switch while embedding was running.
        let still_current = slot
            .lock()
            .map(|g| g.generation == expected_gen)
            .unwrap_or(false);
        if !still_current {
            return BatchStepResult::Preempted;
        }

        // If provider discovered dimension lazily (e.g. Ollama/OpenAI with initial dim=0), update model_registry.
        if let Some(first_vec) = vectors.first() {
            let actual_dim = first_vec.len();
            if spec.dim > 0 && actual_dim != spec.dim {
                let err = AppError::new(
                    ErrorCode::ProviderError,
                    format!(
                        "Embedding dimension mismatch: expected {}, got {actual_dim}",
                        spec.dim
                    ),
                );
                Self::record_error(config, sink, snapshot, &err);
                return BatchStepResult::Paused;
            }
            if spec.dim == 0 && actual_dim > 0 {
                let _ = storage.write(|conn| {
                    upsert_model(
                        conn,
                        &UpsertModelInput {
                            model_id: spec.model_id.clone(),
                            kind: provider_str(spec.provider).to_string(),
                            tier: spec.tier.map(tier_str).map(str::to_string),
                            display_name: spec.display_name.clone(),
                            dim: actual_dim as i32,
                            schema_version: spec.schema_version as i32,
                            config_json: "{}".to_string(),
                            is_active: true,
                        },
                    )
                });
            }
        }

        let write_items: Vec<VectorWriteItem> = pending
            .into_iter()
            .zip(vectors)
            .map(|(p, vec)| VectorWriteItem {
                topic_pk: p.topic_pk,
                embed_hash: p.embed_hash,
                vec,
            })
            .collect();

        match write_embeddings_batch_if_fresh(storage, &spec.model_id, &write_items) {
            Ok((committed, _rejected)) => {
                if let Ok(mut snap) = snapshot.lock() {
                    snap.consecutive_transient_failures = 0;
                    snap.circuit_open_until = None;
                    snap.last_error = None;
                    snap.batches_processed += 1;
                    snap.vectors_committed += committed as u64;
                }
                if let Ok((vector_ready, eligible)) =
                    storage.read(|conn| count_vector_coverage(conn, Some(&spec.model_id)))
                {
                    sink.emit_semantic_progress(SemanticProgressEvent {
                        vector_ready,
                        eligible,
                    });
                    if vector_ready == eligible {
                        let _ = storage
                            .write(|conn| delete_inactive_model_embeddings(conn, &spec.model_id));
                    }
                }
                BatchStepResult::CommittedMore
            }
            Err(err) => {
                Self::record_error(config, sink, snapshot, &err);
                BatchStepResult::Paused
            }
        }
    }

    fn record_error(
        config: &WorkerConfig,
        sink: &Arc<dyn SemanticEventSink>,
        snapshot: &Arc<Mutex<WorkerSnapshot>>,
        err: &AppError,
    ) {
        let fatal = is_fatal_non_retryable_error(err);
        if let Ok(mut snap) = snapshot.lock() {
            snap.last_error = Some(err.message.clone());
            if fatal {
                snap.paused_fatal = true;
                snap.circuit_open_until = None;
            } else {
                snap.consecutive_transient_failures += 1;
                if snap.consecutive_transient_failures >= config.circuit_threshold {
                    snap.circuit_open_until = Some(Instant::now() + config.circuit_cooldown);
                }
            }
        }
        if fatal {
            sink.emit_app_notification(AppNotificationEvent {
                level: NotificationLevel::Error,
                code: err.code.as_str().to_string(),
                message: err.message.clone(),
            });
        }
    }

    /// Sets or clears the active embedder and wakes the worker immediately.
    pub fn set_embedder(&self, embedder: Option<Arc<dyn Embedder>>) {
        if let Ok(mut guard) = self.slot.lock() {
            guard.embedder = embedder;
            guard.generation += 1;
            guard.advised_precise_limit = false;
        }
        self.notify_work();
    }

    pub fn notify_work(&self) {
        let (lock, cvar) = &*self.wake;
        if let Ok(mut seq) = lock.lock() {
            *seq += 1;
            cvar.notify_all();
        }
    }

    pub fn snapshot(&self) -> WorkerSnapshot {
        self.snapshot.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Runs a single synchronous backfill step (useful for deterministic testing).
    pub fn run_once_sync(&self) -> bool {
        let (maybe_embedder, current_gen, advised_precise) = match self.slot.lock() {
            Ok(g) => (g.embedder.clone(), g.generation, g.advised_precise_limit),
            Err(_) => return false,
        };
        let Some(embedder) = maybe_embedder else {
            return false;
        };
        matches!(
            Self::process_one_batch(
                &self.storage,
                &self.config,
                &self.query_gate,
                &self.sink,
                &self.slot,
                &self.snapshot,
                &self.stop_flag,
                embedder.as_ref(),
                current_gen,
                advised_precise,
            ),
            BatchStepResult::CommittedMore
        )
    }

    /// Drains all currently pending batches synchronously (used in deterministic tests).
    pub fn drain_sync(&self) -> usize {
        let mut steps = 0usize;
        while self.run_once_sync() {
            steps += 1;
            if steps > 10_000 {
                break;
            }
        }
        steps
    }

    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        self.notify_work();
        if let Ok(mut guard) = self.handle.lock() {
            if let Some(h) = guard.take() {
                let _ = h.join();
            }
        }
    }
}

impl Drop for SemanticWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

enum BatchStepResult {
    CommittedMore,
    Idle,
    Preempted,
    Paused,
}

fn wait_for_wake_indefinite(wake: &(Mutex<u64>, Condvar), last_seen: u64) -> u64 {
    let (lock, cvar) = wake;
    let Ok(mut guard) = lock.lock() else {
        return last_seen;
    };
    while *guard == last_seen {
        guard = match cvar.wait(guard) {
            Ok(g) => g,
            Err(_) => return last_seen,
        };
    }
    *guard
}

fn wait_for_wake(wake: &(Mutex<u64>, Condvar), last_seen: u64, timeout: Duration) -> u64 {
    let (lock, cvar) = wake;
    let Ok(guard) = lock.lock() else {
        return last_seen;
    };
    if *guard != last_seen {
        return *guard;
    }
    match cvar.wait_timeout(guard, timeout) {
        Ok((g, _)) => *g,
        Err(_) => last_seen,
    }
}

/// Auth, consent, keychain, dimension drift, and manifest/model errors must NOT retry (`design.md §5.3`).
pub fn is_fatal_non_retryable_error(err: &AppError) -> bool {
    match err.code {
        ErrorCode::KeychainUnavailable
        | ErrorCode::ConsentRequired
        | ErrorCode::ModelInvalid
        | ErrorCode::InvalidArgument => true,
        ErrorCode::ProviderError => {
            let msg = err.message.to_ascii_lowercase();
            msg.contains("401")
                || msg.contains("403")
                || msg.contains("authentication")
                || msg.contains("dimension")
                || msg.contains("certificate")
                || msg.contains("tls")
                || msg.contains("missing from os credential store")
        }
        _ => false,
    }
}

pub fn active_semantic_config_to_provider_str(cfg: &SemanticConfig) -> &'static str {
    provider_str(cfg.provider)
}
