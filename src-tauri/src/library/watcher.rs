use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::dto::{
    AppNotificationEvent, DirectoryState, FilesChangedEvent, Id, IndexingProgressEvent,
    IndexingState, IndexingStatus, NotificationLevel,
};
use crate::error::{AppError, ErrorCode};
use crate::library::exclusion::normalize_canonical_path;
use crate::library::scanner::{
    index_file_path_detailed, is_xmind_file, scan_directory, ScannerConfig, SingleFileOutcome,
};
use crate::storage::directories::{get_directory, list_directories, set_directory_state};
use crate::storage::settings::get_scanning_paused_reason;
use crate::storage::Storage;

pub const DEFAULT_DEBOUNCE_MS: u64 = 1500;
pub const DEFAULT_MAX_DIRTY_PATHS: usize = 2048;

#[derive(Debug, Clone)]
pub struct WatcherConfig {
    pub debounce_ms: u64,
    pub max_dirty_paths: usize,
    pub scanner: ScannerConfig,
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            debounce_ms: DEFAULT_DEBOUNCE_MS,
            max_dirty_paths: DEFAULT_MAX_DIRTY_PATHS,
            scanner: ScannerConfig::default(),
        }
    }
}

pub trait EventSink: Send + Sync + 'static {
    fn emit_indexing_progress(&self, event: IndexingProgressEvent);
    fn emit_files_changed(&self, event: FilesChangedEvent);
    fn emit_app_notification(&self, event: AppNotificationEvent);
}

#[derive(Default)]
pub struct NoopEventSink;

impl EventSink for NoopEventSink {
    fn emit_indexing_progress(&self, _event: IndexingProgressEvent) {}
    fn emit_files_changed(&self, _event: FilesChangedEvent) {}
    fn emit_app_notification(&self, _event: AppNotificationEvent) {}
}

#[derive(Debug, Clone)]
struct ProgressSnapshot {
    state: IndexingState,
    current: u64,
    total: u64,
    current_file: Option<String>,
}

impl Default for ProgressSnapshot {
    fn default() -> Self {
        Self {
            state: IndexingState::Idle,
            current: 0,
            total: 0,
            current_file: None,
        }
    }
}

/// Global `last_error` plus the per-directory origin of every error code set on it, so removing or
/// disabling a failing directory can recompute the surviving error sources instead of leaving a
/// sticky banner behind.
#[derive(Clone, Default)]
struct ErrorTracker(Arc<Mutex<TrackerInner>>);

#[derive(Default)]
struct TrackerInner {
    current: Option<String>,
    by_dir: BTreeMap<Id, String>,
}

impl ErrorTracker {
    fn current(&self) -> Option<String> {
        self.0.lock().ok().and_then(|g| g.current.clone())
    }

    fn set(&self, dir_id: Id, code: String) {
        if let Ok(mut g) = self.0.lock() {
            g.by_dir.insert(dir_id, code.clone());
            g.current = Some(code);
        }
    }

    /// A clean scan of `dir_id` resolves its own error and recomputes `last_error` from any
    /// surviving watch errors and other directories' recorded scan errors.
    fn settle_clean(&self, dir_id: Id, active_watch_errors: Vec<String>) {
        self.recompute_after_dir_clear(dir_id, active_watch_errors);
    }

    /// Drops `dir_id` as an error source and recomputes `last_error` from the remaining valid
    /// sources (`watch_errors` of other directories plus other directories' recorded errors).
    fn forget_dir(&self, dir_id: Id, remaining_watch_errors: Vec<String>) {
        self.recompute_after_dir_clear(dir_id, remaining_watch_errors);
    }

    fn recompute_after_dir_clear(&self, dir_id: Id, watch_errors: Vec<String>) {
        if let Ok(mut g) = self.0.lock() {
            g.by_dir.remove(&dir_id);
            let mut sources = watch_errors;
            sources.extend(g.by_dir.values().cloned());
            match g.current.as_ref() {
                Some(cur) if sources.contains(cur) => {}
                _ => {
                    g.current = sources.into_iter().next();
                }
            }
        }
    }

    fn clear(&self) {
        if let Ok(mut g) = self.0.lock() {
            g.by_dir.clear();
            g.current = None;
        }
    }
}

enum WorkerCommand {
    NotifyEvent(notify::Result<Event>),
    ForceRescan(Id),
    Wake,
    Shutdown,
}

type ReadyFilesBatch = Vec<(Id, PathBuf, Vec<PathBuf>)>;

#[derive(Default)]
struct DebounceState {
    /// `(raw_root, pre_normalized_lowercase_root_without_trailing_slash)`
    watched_roots: HashMap<Id, (PathBuf, String)>,
    dirty_paths: HashMap<Id, HashMap<PathBuf, Instant>>,
    rescan_dirs: HashMap<Id, Instant>,
    rescan_count: u64,
}

impl DebounceState {
    fn next_deadline(&self, debounce: Duration) -> Option<Instant> {
        let mut earliest: Option<Instant> = None;
        for &ts in self.rescan_dirs.values() {
            let d = ts + debounce;
            if earliest.is_none_or(|e| d < e) {
                earliest = Some(d);
            }
        }
        for map in self.dirty_paths.values() {
            for &ts in map.values() {
                let d = ts + debounce;
                if earliest.is_none_or(|e| d < e) {
                    earliest = Some(d);
                }
            }
        }
        earliest
    }
}

pub trait DirWatcherBackend: Send {
    fn watch(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()>;
    fn unwatch(&mut self, path: &Path) -> notify::Result<()>;
}

impl DirWatcherBackend for RecommendedWatcher {
    fn watch(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()> {
        Watcher::watch(self, path, recursive_mode)
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        Watcher::unwatch(self, path)
    }
}

pub struct LibraryWatcher {
    storage: Storage,
    config: WatcherConfig,
    sink: Arc<dyn EventSink>,
    watcher: Arc<Mutex<Box<dyn DirWatcherBackend>>>,
    state: Arc<Mutex<DebounceState>>,
    progress: Arc<Mutex<ProgressSnapshot>>,
    last_error: ErrorTracker,
    watch_errors: Arc<Mutex<HashMap<Id, String>>>,
    tx: Sender<WorkerCommand>,
    stop_flag: Arc<AtomicBool>,
    worker_wakeups: Arc<AtomicU64>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl LibraryWatcher {
    pub fn start(
        storage: Storage,
        config: WatcherConfig,
        sink: Arc<dyn EventSink>,
    ) -> Result<Self, AppError> {
        let (tx, rx) = mpsc::channel::<WorkerCommand>();
        let notify_tx = tx.clone();

        let watcher = notify::recommended_watcher(move |res| {
            let _ = notify_tx.send(WorkerCommand::NotifyEvent(res));
        })
        .map_err(|err| {
            AppError::internal(format!("Failed to initialize filesystem watcher: {err}"))
        })?;

        Self::start_with_parts(storage, config, sink, Box::new(watcher), tx, rx)
    }

    /// Starts a watcher using an explicit `DirWatcherBackend` (used by tests to inject watch errors).
    pub fn start_with_backend(
        storage: Storage,
        config: WatcherConfig,
        sink: Arc<dyn EventSink>,
        backend: Box<dyn DirWatcherBackend>,
    ) -> Result<Self, AppError> {
        let (tx, rx) = mpsc::channel::<WorkerCommand>();
        Self::start_with_parts(storage, config, sink, backend, tx, rx)
    }

    fn start_with_parts(
        storage: Storage,
        config: WatcherConfig,
        sink: Arc<dyn EventSink>,
        backend: Box<dyn DirWatcherBackend>,
        tx: Sender<WorkerCommand>,
        rx: Receiver<WorkerCommand>,
    ) -> Result<Self, AppError> {
        let state = Arc::new(Mutex::new(DebounceState::default()));
        let progress = Arc::new(Mutex::new(ProgressSnapshot::default()));
        let last_error = ErrorTracker::default();
        let watch_errors = Arc::new(Mutex::new(HashMap::new()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_wakeups = Arc::new(AtomicU64::new(0));

        let handle = Self::spawn_worker(
            storage.clone(),
            config.clone(),
            Arc::clone(&sink),
            Arc::clone(&state),
            Arc::clone(&progress),
            last_error.clone(),
            Arc::clone(&watch_errors),
            Arc::clone(&stop_flag),
            Arc::clone(&worker_wakeups),
            rx,
        );

        Ok(Self {
            storage,
            config,
            sink,
            watcher: Arc::new(Mutex::new(backend)),
            state,
            progress,
            last_error,
            watch_errors,
            tx,
            stop_flag,
            worker_wakeups,
            worker: Mutex::new(Some(handle)),
        })
    }

    pub fn worker_wakeups_for_test(&self) -> u64 {
        self.worker_wakeups.load(Ordering::Relaxed)
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_worker(
        storage: Storage,
        config: WatcherConfig,
        sink: Arc<dyn EventSink>,
        state: Arc<Mutex<DebounceState>>,
        progress: Arc<Mutex<ProgressSnapshot>>,
        last_error: ErrorTracker,
        watch_errors: Arc<Mutex<HashMap<Id, String>>>,
        stop_flag: Arc<AtomicBool>,
        worker_wakeups: Arc<AtomicU64>,
        rx: Receiver<WorkerCommand>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            let debounce = Duration::from_millis(config.debounce_ms);

            while !stop_flag.load(Ordering::SeqCst) {
                // Zero-wakeup idle wait: block indefinitely on `rx.recv()` when nothing is pending;
                // otherwise sleep precisely until the earliest debounce deadline.
                let next_deadline = state.lock().ok().and_then(|g| g.next_deadline(debounce));
                let recv_res = match next_deadline {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(deadline) => {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        if wait.is_zero() {
                            Err(RecvTimeoutError::Timeout)
                        } else {
                            rx.recv_timeout(wait)
                        }
                    }
                };
                worker_wakeups.fetch_add(1, Ordering::Relaxed);

                match recv_res {
                    Ok(WorkerCommand::Shutdown) => break,
                    Ok(WorkerCommand::Wake) => {}
                    Ok(WorkerCommand::ForceRescan(dir_id)) => {
                        let _ = Self::run_rescan(
                            &storage,
                            &config,
                            &sink,
                            &progress,
                            &last_error,
                            &watch_errors,
                            dir_id,
                        );
                    }
                    Ok(WorkerCommand::NotifyEvent(res)) => {
                        Self::ingest_notify_event(&state, config.max_dirty_paths, res);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }

                // Drain any buffered events right away before checking debounce deadlines.
                while let Ok(cmd) = rx.try_recv() {
                    match cmd {
                        WorkerCommand::Shutdown => {
                            stop_flag.store(true, Ordering::SeqCst);
                            break;
                        }
                        WorkerCommand::Wake => {}
                        WorkerCommand::ForceRescan(dir_id) => {
                            let _ = Self::run_rescan(
                                &storage,
                                &config,
                                &sink,
                                &progress,
                                &last_error,
                                &watch_errors,
                                dir_id,
                            );
                        }
                        WorkerCommand::NotifyEvent(res) => {
                            Self::ingest_notify_event(&state, config.max_dirty_paths, res);
                        }
                    }
                }
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let now = Instant::now();
                let (ready_rescans, ready_files) = Self::collect_ready_work(&state, now, debounce);

                for dir_id in ready_rescans {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    let _ = Self::run_rescan(
                        &storage,
                        &config,
                        &sink,
                        &progress,
                        &last_error,
                        &watch_errors,
                        dir_id,
                    );
                }

                for (dir_id, root, paths) in ready_files {
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }
                    Self::process_dirty_paths(
                        &storage,
                        &config,
                        &sink,
                        &last_error,
                        dir_id,
                        &root,
                        &paths,
                    );
                }
            }
        })
    }

    fn ingest_notify_event(
        state: &Arc<Mutex<DebounceState>>,
        max_dirty_paths: usize,
        res: notify::Result<Event>,
    ) {
        let Ok(mut guard) = state.lock() else {
            return;
        };
        let now = Instant::now();

        match res {
            Ok(event) => {
                if event.need_rescan() {
                    let affected = Self::match_dirs_for_paths(&guard.watched_roots, &event.paths);
                    if affected.is_empty() {
                        let all_ids: Vec<Id> = guard.watched_roots.keys().copied().collect();
                        for dir_id in all_ids {
                            guard.dirty_paths.remove(&dir_id);
                            guard.rescan_dirs.insert(dir_id, now);
                        }
                    } else {
                        for dir_id in affected {
                            guard.dirty_paths.remove(&dir_id);
                            guard.rescan_dirs.insert(dir_id, now);
                        }
                    }
                    return;
                }

                for path in &event.paths {
                    let Some(dir_id) = Self::find_dir_for_path(&guard.watched_roots, path) else {
                        continue;
                    };

                    if let std::collections::hash_map::Entry::Occupied(mut entry) =
                        guard.rescan_dirs.entry(dir_id)
                    {
                        entry.insert(now);
                        continue;
                    }

                    if is_xmind_file(path) {
                        let clean = normalize_path_buf(path);
                        let map = guard.dirty_paths.entry(dir_id).or_default();
                        if !map.contains_key(&clean) && map.len() >= max_dirty_paths {
                            guard.dirty_paths.remove(&dir_id);
                            guard.rescan_dirs.insert(dir_id, now);
                        } else {
                            map.insert(clean, now);
                        }
                    } else if should_trigger_dir_rescan(&event.kind, path) {
                        guard.dirty_paths.remove(&dir_id);
                        guard.rescan_dirs.insert(dir_id, now);
                    }
                }
            }
            Err(err) => {
                let affected = Self::match_dirs_for_paths(&guard.watched_roots, &err.paths);
                if affected.is_empty() {
                    let all_ids: Vec<Id> = guard.watched_roots.keys().copied().collect();
                    for dir_id in all_ids {
                        guard.dirty_paths.remove(&dir_id);
                        guard.rescan_dirs.insert(dir_id, now);
                    }
                } else {
                    for dir_id in affected {
                        guard.dirty_paths.remove(&dir_id);
                        guard.rescan_dirs.insert(dir_id, now);
                    }
                }
            }
        }
    }

    fn collect_ready_work(
        state: &Arc<Mutex<DebounceState>>,
        now: Instant,
        debounce: Duration,
    ) -> (Vec<Id>, ReadyFilesBatch) {
        let Ok(mut guard) = state.lock() else {
            return (Vec::new(), Vec::new());
        };

        let ready_rescans: Vec<Id> = guard
            .rescan_dirs
            .iter()
            .filter(|(_, ts)| now.duration_since(**ts) >= debounce)
            .map(|(id, _)| *id)
            .collect();
        for dir_id in &ready_rescans {
            guard.rescan_dirs.remove(dir_id);
            guard.dirty_paths.remove(dir_id);
            guard.rescan_count += 1;
        }

        let mut ready_files: Vec<(Id, PathBuf, Vec<PathBuf>)> = Vec::new();
        let dir_ids: Vec<Id> = guard.dirty_paths.keys().copied().collect();
        for dir_id in dir_ids {
            if guard.rescan_dirs.contains_key(&dir_id) {
                continue;
            }
            let Some((root, _)) = guard.watched_roots.get(&dir_id).cloned() else {
                guard.dirty_paths.remove(&dir_id);
                continue;
            };
            let Some(map) = guard.dirty_paths.get_mut(&dir_id) else {
                continue;
            };
            let ready: Vec<PathBuf> = map
                .iter()
                .filter(|(_, ts)| now.duration_since(**ts) >= debounce)
                .map(|(p, _)| p.clone())
                .collect();
            for p in &ready {
                map.remove(p);
            }
            if !ready.is_empty() {
                ready_files.push((dir_id, root, ready));
            }
            if map.is_empty() {
                guard.dirty_paths.remove(&dir_id);
            }
        }

        (ready_rescans, ready_files)
    }

    fn run_rescan(
        storage: &Storage,
        config: &WatcherConfig,
        sink: &Arc<dyn EventSink>,
        progress: &Arc<Mutex<ProgressSnapshot>>,
        last_error: &ErrorTracker,
        watch_errors: &Arc<Mutex<HashMap<Id, String>>>,
        dir_id: Id,
    ) -> Result<(), AppError> {
        if storage.read(get_scanning_paused_reason)?.is_some() {
            let idle = IndexingProgressEvent {
                state: IndexingState::Idle,
                current: 0,
                total: 0,
                current_file: None,
            };
            if let Ok(mut p) = progress.lock() {
                *p = ProgressSnapshot {
                    state: idle.state,
                    current: idle.current,
                    total: idle.total,
                    current_file: None,
                };
            }
            sink.emit_indexing_progress(idle);
            return Err(AppError::new(
                ErrorCode::Busy,
                "Scanning is paused after database recovery until confirmed",
            ));
        }

        let cb = |ev: IndexingProgressEvent| {
            if let Ok(mut p) = progress.lock() {
                *p = ProgressSnapshot {
                    state: ev.state,
                    current: ev.current,
                    total: ev.total,
                    current_file: ev.current_file.clone(),
                };
            }
            sink.emit_indexing_progress(ev);
        };
        match scan_directory(storage, dir_id, &config.scanner, Some(&cb)) {
            Ok(report) => {
                if report.offline {
                    last_error.set(dir_id, "OFFLINE".to_string());
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code: "OFFLINE".to_string(),
                        message: "Managed directory is offline or unreachable".to_string(),
                    });
                } else if !report.walk_complete || report.walk_errors > 0 {
                    let code = report
                        .last_error
                        .clone()
                        .unwrap_or_else(|| "IO_ERROR".to_string());
                    last_error.set(dir_id, code.clone());
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code,
                        message: "Some subdirectories could not be read during scan".to_string(),
                    });
                } else if report.failed > 0 {
                    let code = report
                        .last_error
                        .clone()
                        .unwrap_or_else(|| "PARSE_FAILED".to_string());
                    last_error.set(dir_id, code.clone());
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code,
                        message: format!("{} file(s) failed to index during scan", report.failed),
                    });
                } else {
                    let active_watch_errors = watch_errors
                        .lock()
                        .map(|we| {
                            let mut errs: Vec<String> =
                                we.get(&dir_id).cloned().into_iter().collect();
                            errs.extend(
                                we.iter()
                                    .filter(|(id, _)| **id != dir_id)
                                    .map(|(_, code)| code.clone()),
                            );
                            errs
                        })
                        .unwrap_or_default();
                    last_error.settle_clean(dir_id, active_watch_errors);
                }

                if report.added > 0 || report.removed > 0 || report.modified > 0 {
                    sink.emit_files_changed(FilesChangedEvent {
                        dir_id,
                        added: report.added,
                        removed: report.removed,
                        modified: report.modified,
                    });
                }
                Ok(())
            }
            Err(err) => {
                Self::emit_terminal_error(sink, progress, last_error, dir_id, &err);
                Err(err)
            }
        }
    }

    fn emit_terminal_error(
        sink: &Arc<dyn EventSink>,
        progress: &Arc<Mutex<ProgressSnapshot>>,
        last_error: &ErrorTracker,
        dir_id: Id,
        err: &AppError,
    ) {
        tracing::warn!(
            stage = "watcher_scan",
            dir_id = dir_id,
            code = err.code.as_str(),
            "directory scan exited with error"
        );
        last_error.set(dir_id, err.code.as_str().to_string());
        let idle = IndexingProgressEvent {
            state: IndexingState::Idle,
            current: 0,
            total: 0,
            current_file: None,
        };
        if let Ok(mut p) = progress.lock() {
            *p = ProgressSnapshot {
                state: idle.state,
                current: idle.current,
                total: idle.total,
                current_file: None,
            };
        }
        sink.emit_indexing_progress(idle);
        sink.emit_app_notification(AppNotificationEvent {
            level: NotificationLevel::Error,
            code: err.code.as_str().to_string(),
            message: format!("Directory scan failed ({})", err.code.as_str()),
        });
    }

    fn process_dirty_paths(
        storage: &Storage,
        config: &WatcherConfig,
        sink: &Arc<dyn EventSink>,
        last_error: &ErrorTracker,
        dir_id: Id,
        root: &Path,
        paths: &[PathBuf],
    ) {
        if !root.exists() {
            let _ = storage.write(|conn| {
                set_directory_state(conn, dir_id, DirectoryState::Offline)?;
                Ok(())
            });
            last_error.set(dir_id, "OFFLINE".to_string());
            sink.emit_app_notification(AppNotificationEvent {
                level: NotificationLevel::Warn,
                code: "OFFLINE".to_string(),
                message: "Managed directory is offline or unreachable".to_string(),
            });
            sink.emit_indexing_progress(IndexingProgressEvent {
                state: IndexingState::Idle,
                current: 0,
                total: 0,
                current_file: None,
            });
            return;
        }

        let mut added = 0u64;
        let mut removed = 0u64;
        let mut modified = 0u64;

        for path in paths {
            match index_file_path_detailed(storage, dir_id, root, path, &config.scanner) {
                Ok((SingleFileOutcome::Added, _)) => added += 1,
                Ok((SingleFileOutcome::Modified, _)) => modified += 1,
                Ok((SingleFileOutcome::Removed, _)) => removed += 1,
                Ok((SingleFileOutcome::Unchanged, _)) => {}
                Ok((SingleFileOutcome::Failed, reason)) => {
                    let code = reason.unwrap_or_else(|| "PARSE_FAILED".to_string());
                    last_error.set(dir_id, code.clone());
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code,
                        message: "A file failed to index during incremental update".to_string(),
                    });
                }
                Err(err) => {
                    tracing::warn!(
                        stage = "watcher_dirty_path",
                        dir_id = dir_id,
                        code = err.code.as_str(),
                        "incremental file indexing failed"
                    );
                    last_error.set(dir_id, err.code.as_str().to_string());
                    sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Error,
                        code: err.code.as_str().to_string(),
                        message: format!("Incremental indexing failed ({})", err.code.as_str()),
                    });
                }
            }
        }

        if added > 0 || removed > 0 || modified > 0 {
            sink.emit_files_changed(FilesChangedEvent {
                dir_id,
                added,
                removed,
                modified,
            });
        }
    }

    fn find_dir_for_path(
        watched_roots: &HashMap<Id, (PathBuf, String)>,
        path: &Path,
    ) -> Option<Id> {
        let norm_path = normalize_canonical_path(path).to_lowercase();
        let mut best: Option<(usize, Id)> = None;
        for (&dir_id, (_, root_norm)) in watched_roots {
            let matches = norm_path == *root_norm
                || norm_path
                    .strip_prefix(root_norm.as_str())
                    .is_some_and(|rest| rest.starts_with('/'));
            if matches {
                let len = root_norm.len();
                if best.is_none_or(|(best_len, _)| len > best_len) {
                    best = Some((len, dir_id));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    fn match_dirs_for_paths(
        watched_roots: &HashMap<Id, (PathBuf, String)>,
        paths: &[PathBuf],
    ) -> Vec<Id> {
        let mut ids = Vec::new();
        for p in paths {
            if let Some(id) = Self::find_dir_for_path(watched_roots, p) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Registers a `notify` watch FIRST, then performs an initial incremental scan (`design.md §4.2`).
    pub fn watch_and_scan_directory(&self, dir_id: Id) -> Result<(), AppError> {
        if self.storage.read(get_scanning_paused_reason)?.is_some() {
            self.emit_idle_terminal();
            return Err(AppError::new(
                ErrorCode::Busy,
                "Scanning is paused after database recovery until confirmed",
            ));
        }

        let dir = self
            .storage
            .read(|conn| get_directory(conn, dir_id))?
            .ok_or_else(|| AppError::not_found("Directory not found"))?;
        if !dir.enabled {
            self.emit_idle_terminal();
            return Ok(());
        }
        let root = PathBuf::from(&dir.path);

        if root.exists() {
            let watch_res = match self.watcher.lock() {
                Ok(mut w) => w.watch(&root, RecursiveMode::Recursive),
                Err(_) => Err(notify::Error::generic("Filesystem watcher lock poisoned")),
            };
            match watch_res {
                Ok(()) => {
                    let root_norm = normalize_canonical_path(&root)
                        .trim_end_matches('/')
                        .to_lowercase();
                    if let Ok(mut guard) = self.state.lock() {
                        guard.watched_roots.insert(dir_id, (root, root_norm));
                    }
                    if let Ok(mut we) = self.watch_errors.lock() {
                        we.remove(&dir_id);
                    }
                }
                Err(watch_err) => {
                    // `notify::Error`'s Display embeds the watched paths; log only a path-free kind.
                    tracing::warn!(
                        stage = "watch_register",
                        dir_id = dir_id,
                        kind = notify_error_kind(&watch_err),
                        "failed to register filesystem watcher"
                    );
                    if let Ok(mut we) = self.watch_errors.lock() {
                        we.insert(dir_id, "IO_ERROR".to_string());
                    }
                    self.last_error.set(dir_id, "IO_ERROR".to_string());
                    self.sink.emit_app_notification(AppNotificationEvent {
                        level: NotificationLevel::Warn,
                        code: "IO_ERROR".to_string(),
                        message: "Failed to register filesystem watcher for directory".to_string(),
                    });
                }
            }
        }

        Self::run_rescan(
            &self.storage,
            &self.config,
            &self.sink,
            &self.progress,
            &self.last_error,
            &self.watch_errors,
            dir_id,
        )
    }

    pub fn is_watching(&self, dir_id: Id) -> bool {
        self.state
            .lock()
            .map(|g| g.watched_roots.contains_key(&dir_id))
            .unwrap_or(false)
    }

    pub fn emit_idle_terminal(&self) {
        let idle = IndexingProgressEvent {
            state: IndexingState::Idle,
            current: 0,
            total: 0,
            current_file: None,
        };
        if let Ok(mut p) = self.progress.lock() {
            *p = ProgressSnapshot {
                state: idle.state,
                current: idle.current,
                total: idle.total,
                current_file: None,
            };
        }
        self.sink.emit_indexing_progress(idle);
    }

    pub fn report_background_error(&self, dir_id: Id, err: &AppError) {
        Self::emit_terminal_error(&self.sink, &self.progress, &self.last_error, dir_id, err);
    }

    /// Watches and scans all enabled directories at startup.
    pub fn start_all(&self) -> Result<(), AppError> {
        let dirs = self.storage.read(list_directories)?;
        let mut any_enabled = false;
        for dir in dirs {
            if dir.enabled {
                any_enabled = true;
                self.watch_and_scan_directory(dir.id)?;
            }
        }
        if !any_enabled {
            self.clear_all_errors();
            self.emit_idle_terminal();
        }
        Ok(())
    }

    /// Watches and scans all enabled directories while guaranteeing terminal progress and error notifications.
    pub fn start_all_with_reporting(&self) {
        let dirs = match self.storage.read(list_directories) {
            Ok(d) => d,
            Err(err) => {
                self.report_background_error(0, &err);
                return;
            }
        };
        let mut any_enabled = false;
        for dir in dirs {
            if dir.enabled {
                any_enabled = true;
                if let Err(err) = self.watch_and_scan_directory(dir.id) {
                    self.report_background_error(dir.id, &err);
                }
            }
        }
        if !any_enabled {
            self.clear_all_errors();
            self.emit_idle_terminal();
        }
    }

    /// With no enabled directory left there is no valid error source: reset the global banner state.
    fn clear_all_errors(&self) {
        if let Ok(mut we) = self.watch_errors.lock() {
            we.clear();
        }
        self.last_error.clear();
    }

    pub fn unwatch_directory(&self, dir_id: Id) {
        let removed_root = if let Ok(mut guard) = self.state.lock() {
            guard.dirty_paths.remove(&dir_id);
            guard.rescan_dirs.remove(&dir_id);
            guard.watched_roots.remove(&dir_id).map(|(p, _)| p)
        } else {
            None
        };
        let remaining_watch_errors = match self.watch_errors.lock() {
            Ok(mut we) => {
                we.remove(&dir_id);
                we.values().cloned().collect()
            }
            Err(_) => Vec::new(),
        };
        if let Some(root) = removed_root {
            if let Ok(mut w) = self.watcher.lock() {
                let _ = w.unwatch(&root);
            }
        }
        self.last_error.forget_dir(dir_id, remaining_watch_errors);
        // Re-announce the latest (unchanged) progress so subscribers refresh the recomputed status.
        let snap = self.progress.lock().map(|g| g.clone()).unwrap_or_default();
        self.sink.emit_indexing_progress(IndexingProgressEvent {
            state: snap.state,
            current: snap.current,
            total: snap.total,
            current_file: snap.current_file,
        });
    }

    pub fn trigger_rescan_async(&self, dir_id: Id) -> Result<(), AppError> {
        if self.storage.read(get_scanning_paused_reason)?.is_some() {
            return Err(AppError::new(
                ErrorCode::Busy,
                "Scanning is paused after database recovery until confirmed",
            ));
        }
        let exists = self
            .storage
            .read(|conn| get_directory(conn, dir_id))?
            .is_some();
        if !exists {
            return Err(AppError::not_found("Directory not found"));
        }
        let _ = self.tx.send(WorkerCommand::ForceRescan(dir_id));
        Ok(())
    }

    /// Feeds synthetic events directly into the debounce pipeline (used by deterministic tests).
    pub fn inject_event_for_test(&self, res: notify::Result<Event>) {
        Self::ingest_notify_event(&self.state, self.config.max_dirty_paths, res);
        let _ = self.tx.send(WorkerCommand::Wake);
    }

    pub fn rescan_count(&self) -> u64 {
        self.state.lock().map(|g| g.rescan_count).unwrap_or(0)
    }

    pub fn indexing_status(&self) -> Result<IndexingStatus, AppError> {
        let snap = self.progress.lock().map(|g| g.clone()).unwrap_or_default();
        let last_error = self.last_error.current();
        let (failed_files, embed_pending, paused_reason) = self.storage.read(|conn| {
            let failed: i64 = conn.query_row(
                "SELECT COUNT(*) FROM files f
                 JOIN directories d ON d.id = f.dir_id
                 WHERE d.enabled = 1 AND f.excluded = 0 AND f.status IN ('failed', 'stale')",
                [],
                |r| r.get(0),
            )?;
            let active_model: Option<String> = conn
                .query_row(
                    "SELECT model_id FROM model_registry WHERE is_active = 1 LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .ok();
            let pending: i64 = if let Some(mid) = active_model {
                conn.query_row(
                    "SELECT COUNT(*)
                     FROM topics t
                     JOIN files f ON f.id = t.file_id
                     JOIN directories d ON d.id = f.dir_id
                     LEFT JOIN embeddings e ON e.topic_pk = t.id AND e.model_id = ?1
                     WHERE d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'
                       AND (e.topic_pk IS NULL OR e.embed_hash != t.embed_hash)",
                    [mid],
                    |r| r.get(0),
                )?
            } else {
                0
            };
            let paused_reason = get_scanning_paused_reason(conn)?;
            Ok((failed.max(0) as u64, pending.max(0) as u64, paused_reason))
        })?;

        Ok(IndexingStatus {
            state: snap.state,
            current: snap.current,
            total: snap.total,
            current_file: snap.current_file,
            failed_files,
            embed_pending,
            paused_reason,
            last_error,
            startup_notices: None,
        })
    }

    pub fn shutdown(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.tx.send(WorkerCommand::Shutdown);
        if let Ok(mut guard) = self.worker.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Path-free classification of a `notify::Error` that is safe to log: `Error`'s `Display`/`Debug`
/// include the watched `paths`, which logs must never contain (design.md privacy red line).
pub fn notify_error_kind(err: &notify::Error) -> &'static str {
    match &err.kind {
        notify::ErrorKind::Generic(_) => "generic",
        notify::ErrorKind::Io(_) => "io",
        notify::ErrorKind::PathNotFound => "path_not_found",
        notify::ErrorKind::WatchNotFound => "watch_not_found",
        notify::ErrorKind::InvalidConfig(_) => "invalid_config",
        notify::ErrorKind::MaxFilesWatch => "max_files_watch",
        _ => "other",
    }
}

fn normalize_path_buf(path: &Path) -> PathBuf {
    PathBuf::from(normalize_canonical_path(path))
}

fn should_trigger_dir_rescan(kind: &EventKind, path: &Path) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        let lower = name.to_lowercase();
        if lower.starts_with('~')
            || lower.ends_with(".tmp")
            || lower.ends_with(".bak")
            || lower.ends_with(".swp")
            || lower.ends_with(".part")
        {
            return false;
        }
    }
    if path.is_dir() {
        return true;
    }
    // Deleted/renamed directory without extension
    path.extension().is_none()
        && matches!(
            kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        )
}
