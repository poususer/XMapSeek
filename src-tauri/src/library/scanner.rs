use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use rusqlite::params;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::dto::{DirectoryState, Id, IndexingProgressEvent, IndexingState};
use crate::error::{AppError, ErrorCode};
use crate::library::diff::{
    apply_file_diff, apply_file_diff_in_tx, precompute_topics_lex, FileMetaInput,
    PrecomputedTopicLex,
};
use crate::library::is_reparse_point;
use crate::parser::flatten::{flatten_parsed_file, FlattenedTopic};
use crate::parser::limits::{ParserLimits, MAX_CONCURRENT_PARSES};
use crate::parser::{ParsedFormat, Parser, XmindParser};
use crate::storage::directories::{get_directory, set_directory_state};
use crate::storage::files::{
    delete_file, get_file_by_key, list_files_by_dir, mark_file_status, upsert_file, FileRecord,
    UpsertFileInput,
};
use crate::storage::Storage;

pub const CURRENT_PARSER_VERSION: i32 = 1;
const SCAN_COMMIT_BATCH_SIZE: usize = 16;

#[derive(Debug, Clone)]
pub struct ScannerConfig {
    pub sharing_retry_delays_ms: [u64; 3],
}

impl Default for ScannerConfig {
    fn default() -> Self {
        Self {
            sharing_retry_delays_ms: [1000, 2000, 4000],
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub dir_id: Id,
    pub offline: bool,
    pub walk_complete: bool,
    pub walk_errors: u64,
    pub last_error: Option<String>,
    pub added: u64,
    pub removed: u64,
    pub modified: u64,
    pub skipped: u64,
    pub failed: u64,
}

#[derive(Debug, Clone)]
pub enum WalkItem {
    File(PathBuf),
    Error { depth: usize, reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleFileOutcome {
    Added,
    Modified,
    Removed,
    Unchanged,
    Failed,
}

pub fn is_xmind_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xmind"))
}

fn dir_is_reachable(root: &Path) -> bool {
    match fs::symlink_metadata(root) {
        Ok(meta) => meta.is_dir() && !meta.file_type().is_symlink() && !is_reparse_point(&meta),
        Err(_) => false,
    }
}

pub fn compute_rel_parts(
    root: &Path,
    full_path: &Path,
) -> Option<(String, String, String, String, String)> {
    let rel = full_path.strip_prefix(root).ok()?;
    let segments: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(os) => {
                let lossy = os.to_string_lossy();
                if lossy.is_ascii() {
                    Some(lossy.into_owned())
                } else {
                    Some(lossy.nfc().collect::<String>())
                }
            }
            _ => None,
        })
        .collect();
    if segments.is_empty() {
        return None;
    }
    let rel_path = segments.join("/");
    let rel_key = rel_path.to_lowercase();
    let subdir = if segments.len() > 1 {
        segments[0].to_lowercase()
    } else {
        String::new()
    };
    let file_name = segments.last()?.clone();
    let file_stem = Path::new(&file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&file_name)
        .to_string();
    Some((rel_path, rel_key, subdir, file_name, file_stem))
}

fn read_size_and_mtime_ms(meta: &fs::Metadata) -> (i64, i64) {
    let size = meta.len() as i64;
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    (size, mtime_ms)
}

fn is_sharing_violation(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(32)
}

fn read_bytes_with_retry(path: &Path, config: &ScannerConfig) -> Result<Vec<u8>, std::io::Error> {
    for (attempt, delay_ms) in config.sharing_retry_delays_ms.iter().enumerate() {
        match fs::read(path) {
            Ok(bytes) => return Ok(bytes),
            Err(err)
                if is_sharing_violation(&err) && attempt < config.sharing_retry_delays_ms.len() =>
            {
                thread::sleep(Duration::from_millis(*delay_ms));
            }
            Err(err) => return Err(err),
        }
    }
    fs::read(path)
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn format_to_str(fmt: ParsedFormat) -> &'static str {
    match fmt {
        ParsedFormat::Json => "json",
        ParsedFormat::Xml => "xml",
    }
}

/// Scans all managed, enabled directories in sequence.
pub fn scan_all_enabled_directories(
    storage: &Storage,
    config: &ScannerConfig,
    progress_cb: Option<&dyn Fn(IndexingProgressEvent)>,
) -> Result<Vec<ScanReport>, AppError> {
    let dirs = storage.read(crate::storage::directories::list_directories)?;
    let mut reports = Vec::new();
    for dir in dirs {
        if dir.enabled {
            reports.push(scan_directory(storage, dir.id, config, progress_cb)?);
        }
    }
    Ok(reports)
}

/// Incrementally scans a single managed directory (`W2-B02`).
pub fn scan_directory(
    storage: &Storage,
    dir_id: Id,
    config: &ScannerConfig,
    progress_cb: Option<&dyn Fn(IndexingProgressEvent)>,
) -> Result<ScanReport, AppError> {
    let dir = storage
        .read(|conn| get_directory(conn, dir_id))?
        .ok_or_else(|| AppError::not_found("Directory not found"))?;
    let root = PathBuf::from(&dir.path);

    let items = WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_map(|entry_res| match entry_res {
            Ok(entry) => {
                if entry.file_type().is_symlink() {
                    return None;
                }
                if let Ok(meta) = fs::symlink_metadata(entry.path()) {
                    if is_reparse_point(&meta) {
                        return None;
                    }
                }
                if entry.file_type().is_file() && is_xmind_file(entry.path()) {
                    Some(WalkItem::File(entry.into_path()))
                } else {
                    None
                }
            }
            Err(err) => Some(WalkItem::Error {
                depth: err.depth(),
                reason: err.to_string(),
            }),
        });

    scan_directory_with_items(storage, dir_id, config, progress_cb, items)
}

/// Core incremental directory scanner accepting an explicit walk-item stream.
pub fn scan_directory_with_items<I>(
    storage: &Storage,
    dir_id: Id,
    config: &ScannerConfig,
    progress_cb: Option<&dyn Fn(IndexingProgressEvent)>,
    items: I,
) -> Result<ScanReport, AppError>
where
    I: IntoIterator<Item = WalkItem>,
{
    let emit_idle = |current: u64, total: u64| {
        if let Some(cb) = progress_cb {
            cb(IndexingProgressEvent {
                state: IndexingState::Idle,
                current,
                total,
                current_file: None,
            });
        }
    };

    let dir = storage
        .read(|conn| get_directory(conn, dir_id))?
        .ok_or_else(|| AppError::not_found("Directory not found"))?;
    let root = PathBuf::from(&dir.path);

    if !dir_is_reachable(&root) {
        storage.write(|conn| {
            set_directory_state(conn, dir_id, DirectoryState::Offline)?;
            Ok(())
        })?;
        emit_idle(0, 0);
        return Ok(ScanReport {
            dir_id,
            offline: true,
            walk_complete: false,
            last_error: Some("OFFLINE".to_string()),
            ..Default::default()
        });
    }

    storage.write(|conn| {
        set_directory_state(conn, dir_id, DirectoryState::Scanning)?;
        Ok(())
    })?;

    if let Some(cb) = progress_cb {
        cb(IndexingProgressEvent {
            state: IndexingState::Scanning,
            current: 0,
            total: 0,
            current_file: None,
        });
    }

    let res = scan_reachable_dir_body(storage, dir_id, &root, config, progress_cb, items);
    if res.is_err() {
        let fallback_state = if dir_is_reachable(&root) {
            DirectoryState::Watching
        } else {
            DirectoryState::Offline
        };
        let _ = storage.write(|conn| {
            set_directory_state(conn, dir_id, fallback_state)?;
            Ok(())
        });
        emit_idle(0, 0);
    }
    res
}

struct FailedFilePayload {
    existing: Option<FileRecord>,
    rel_path: String,
    rel_key: String,
    subdir: String,
    file_name: String,
    file_stem: String,
    file_size: i64,
    mtime_ms: i64,
    reason_code: String,
}

enum PreparedFileWork {
    Unchanged,
    TouchMeta {
        file_id: Id,
        file_size: i64,
        mtime_ms: i64,
    },
    Remove {
        file_id: Id,
    },
    Upsert {
        meta: Box<FileMetaInput>,
        flattened: Vec<FlattenedTopic>,
        precomputed: Vec<PrecomputedTopicLex>,
    },
    Failed(Box<FailedFilePayload>),
    Err(AppError),
}

fn prepare_file_work(
    dir_id: Id,
    root: &Path,
    full_path: &Path,
    existing: Option<&FileRecord>,
    config: &ScannerConfig,
) -> PreparedFileWork {
    let Some((rel_path, rel_key, subdir, file_name, file_stem)) =
        compute_rel_parts(root, full_path)
    else {
        return PreparedFileWork::Unchanged;
    };

    let sym_meta = match fs::symlink_metadata(full_path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return match existing {
                Some(rec) => PreparedFileWork::Remove { file_id: rec.id },
                None => PreparedFileWork::Unchanged,
            };
        }
        Err(err) => return PreparedFileWork::Err(AppError::from(err)),
    };

    if sym_meta.file_type().is_symlink() || is_reparse_point(&sym_meta) || !sym_meta.is_file() {
        return PreparedFileWork::Unchanged;
    }

    let (file_size, mtime_ms) = read_size_and_mtime_ms(&sym_meta);
    if let Some(rec) = existing {
        if rec.file_size == file_size
            && rec.mtime_ms == mtime_ms
            && rec.status == "ok"
            && rec.parser_version == CURRENT_PARSER_VERSION
        {
            return PreparedFileWork::Unchanged;
        }
    }

    let bytes = match read_bytes_with_retry(full_path, config) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return match existing {
                Some(rec) => PreparedFileWork::Remove { file_id: rec.id },
                None => PreparedFileWork::Unchanged,
            };
        }
        Err(err) => {
            let reason_code = if is_sharing_violation(&err) {
                "FILE_IN_USE"
            } else {
                "IO_ERROR"
            };
            return PreparedFileWork::Failed(Box::new(FailedFilePayload {
                existing: existing.cloned(),
                rel_path,
                rel_key,
                subdir,
                file_name,
                file_stem,
                file_size,
                mtime_ms,
                reason_code: reason_code.to_string(),
            }));
        }
    };

    let file_hash = sha256_hex(&bytes);
    if let Some(rec) = existing {
        if rec.file_hash.as_deref() == Some(file_hash.as_str())
            && rec.status == "ok"
            && rec.parser_version == CURRENT_PARSER_VERSION
        {
            return PreparedFileWork::TouchMeta {
                file_id: rec.id,
                file_size,
                mtime_ms,
            };
        }
    }

    let limits = ParserLimits::default();
    let parser = XmindParser::with_limits(limits);
    let parsed = match parser.parse_bytes(&bytes) {
        Ok(p) => p,
        Err(err) => {
            return PreparedFileWork::Failed(Box::new(FailedFilePayload {
                existing: existing.cloned(),
                rel_path,
                rel_key,
                subdir,
                file_name,
                file_stem,
                file_size,
                mtime_ms,
                reason_code: err.code.as_str().to_string(),
            }));
        }
    };

    let flattened = match flatten_parsed_file(&file_stem, &parsed, &limits) {
        Ok(f) => f,
        Err(err) => {
            return PreparedFileWork::Failed(Box::new(FailedFilePayload {
                existing: existing.cloned(),
                rel_path,
                rel_key,
                subdir,
                file_name,
                file_stem,
                file_size,
                mtime_ms,
                reason_code: err.code.as_str().to_string(),
            }));
        }
    };

    let precomputed = precompute_topics_lex(&flattened);
    let meta = FileMetaInput {
        dir_id,
        rel_path,
        rel_key,
        subdir,
        file_name,
        file_stem,
        file_size,
        mtime_ms,
        file_hash: Some(file_hash),
        format: format_to_str(parsed.format).to_string(),
        parser_version: CURRENT_PARSER_VERSION,
        sheet_count: parsed.sheets.len() as i64,
    };

    PreparedFileWork::Upsert {
        meta: Box::new(meta),
        flattened,
        precomputed,
    }
}

fn scan_reachable_dir_body<I>(
    storage: &Storage,
    dir_id: Id,
    root: &Path,
    config: &ScannerConfig,
    progress_cb: Option<&dyn Fn(IndexingProgressEvent)>,
    items: I,
) -> Result<ScanReport, AppError>
where
    I: IntoIterator<Item = WalkItem>,
{
    let emit_idle = |current: u64, total: u64| {
        if let Some(cb) = progress_cb {
            cb(IndexingProgressEvent {
                state: IndexingState::Idle,
                current,
                total,
                current_file: None,
            });
        }
    };

    let mut discovered: Vec<PathBuf> = Vec::new();
    let mut walk_complete = true;
    let mut walk_errors = 0u64;
    let mut root_unreachable = false;

    for item in items {
        match item {
            WalkItem::File(path) => discovered.push(path),
            WalkItem::Error { depth, reason: _ } => {
                walk_complete = false;
                walk_errors += 1;
                tracing::warn!(
                    stage = "scan_walk",
                    dir_id = dir_id,
                    depth = depth,
                    walk_errors = walk_errors,
                    "directory walk encountered an error; marking walk incomplete"
                );
                if !dir_is_reachable(root) || depth == 0 {
                    root_unreachable = true;
                    break;
                }
            }
        }
    }

    if root_unreachable {
        storage.write(|conn| {
            set_directory_state(conn, dir_id, DirectoryState::Offline)?;
            Ok(())
        })?;
        emit_idle(0, 0);
        return Ok(ScanReport {
            dir_id,
            offline: true,
            walk_complete: false,
            walk_errors,
            last_error: Some("OFFLINE".to_string()),
            ..Default::default()
        });
    }

    discovered.sort();
    let total = discovered.len() as u64;
    let mut report = ScanReport {
        dir_id,
        offline: false,
        walk_complete,
        walk_errors,
        last_error: if !walk_complete {
            Some("IO_ERROR".to_string())
        } else {
            None
        },
        ..Default::default()
    };

    // Single upfront snapshot of existing files in this directory eliminates N per-file DB reads.
    let existing_files = storage.read(|conn| list_files_by_dir(conn, dir_id))?;
    let existing_by_key: HashMap<String, FileRecord> = existing_files
        .into_iter()
        .map(|f| (f.rel_key.clone(), f))
        .collect();
    let mut seen_rel_keys = HashSet::with_capacity(discovered.len());

    let mut items_with_keys: Vec<(usize, &PathBuf, Option<String>, Option<String>)> =
        Vec::with_capacity(discovered.len());
    for (idx, path) in discovered.iter().enumerate() {
        if let Some((_, rel_key, _, file_name, _)) = compute_rel_parts(root, path) {
            seen_rel_keys.insert(rel_key.clone());
            items_with_keys.push((idx, path, Some(rel_key), Some(file_name)));
        } else {
            items_with_keys.push((idx, path, None, None));
        }
    }

    // Parse + flatten + lex-encode in bounded parallel batches, then commit each batch in one SQLite tx.
    let concurrency = MAX_CONCURRENT_PARSES.max(1);
    for chunk in items_with_keys.chunks(SCAN_COMMIT_BATCH_SIZE) {
        let prepared_batch: Vec<(usize, Option<String>, PreparedFileWork)> = if concurrency > 1
            && chunk.len() > 1
        {
            let sub_chunk_size = chunk.len().div_ceil(concurrency);
            thread::scope(|s| {
                let mut handles = Vec::new();
                for sub in chunk.chunks(sub_chunk_size) {
                    let existing_ref = &existing_by_key;
                    handles.push(s.spawn(move || {
                        sub.iter()
                            .map(|(idx, path, rel_key, file_name)| {
                                let existing = rel_key.as_deref().and_then(|k| existing_ref.get(k));
                                let work = prepare_file_work(dir_id, root, path, existing, config);
                                (*idx, file_name.clone(), work)
                            })
                            .collect::<Vec<_>>()
                    }));
                }
                let mut merged = Vec::with_capacity(chunk.len());
                for h in handles {
                    merged.extend(h.join().unwrap_or_default());
                }
                merged
            })
        } else {
            chunk
                .iter()
                .map(|(idx, path, rel_key, file_name)| {
                    let existing = rel_key.as_deref().and_then(|k| existing_by_key.get(k));
                    let work = prepare_file_work(dir_id, root, path, existing, config);
                    (*idx, file_name.clone(), work)
                })
                .collect()
        };

        for (idx, file_name, _) in &prepared_batch {
            if let (Some(cb), Some(name)) = (progress_cb, file_name) {
                cb(IndexingProgressEvent {
                    state: IndexingState::Indexing,
                    current: (*idx + 1) as u64,
                    total,
                    current_file: Some(name.clone()),
                });
            }
        }

        let needs_db_write = prepared_batch
            .iter()
            .any(|(_, _, w)| !matches!(w, PreparedFileWork::Unchanged | PreparedFileWork::Err(_)));

        if needs_db_write {
            let batch_outcomes = storage.write(|conn| {
                let tx = conn.transaction()?;
                let mut outcomes = Vec::with_capacity(prepared_batch.len());
                for (_, _, work) in &prepared_batch {
                    match work {
                        PreparedFileWork::Unchanged => {
                            outcomes.push(Ok((SingleFileOutcome::Unchanged, None)));
                        }
                        PreparedFileWork::TouchMeta {
                            file_id,
                            file_size,
                            mtime_ms,
                        } => {
                            let mut stmt = tx.prepare_cached(
                                "UPDATE files SET file_size = ?2, mtime_ms = ?3 WHERE id = ?1",
                            )?;
                            stmt.execute(params![file_id, file_size, mtime_ms])?;
                            outcomes.push(Ok((SingleFileOutcome::Unchanged, None)));
                        }
                        PreparedFileWork::Remove { file_id } => {
                            tx.prepare_cached(
                                "DELETE FROM topics_fts WHERE rowid IN (SELECT id FROM topics WHERE file_id = ?1)",
                            )?
                            .execute(params![file_id])?;
                            tx.prepare_cached("DELETE FROM files WHERE id = ?1")?
                                .execute(params![file_id])?;
                            outcomes.push(Ok((SingleFileOutcome::Removed, None)));
                        }
                        PreparedFileWork::Upsert {
                            meta,
                            flattened,
                            precomputed,
                        } => {
                            let out =
                                apply_file_diff_in_tx(&tx, meta, flattened, Some(precomputed))?;
                            outcomes.push(Ok((
                                if out.is_new_file {
                                    SingleFileOutcome::Added
                                } else {
                                    SingleFileOutcome::Modified
                                },
                                None,
                            )));
                        }
                        PreparedFileWork::Failed(payload) => {
                            record_file_failure_in_tx(
                                &tx,
                                payload.existing.as_ref(),
                                dir_id,
                                &payload.rel_path,
                                &payload.rel_key,
                                &payload.subdir,
                                &payload.file_name,
                                &payload.file_stem,
                                payload.file_size,
                                payload.mtime_ms,
                                &payload.reason_code,
                            )?;
                            outcomes.push(Ok((
                                SingleFileOutcome::Failed,
                                Some(payload.reason_code.clone()),
                            )));
                        }
                        PreparedFileWork::Err(err) => {
                            outcomes.push(Err(err.clone()));
                        }
                    }
                }
                tx.commit()?;
                Ok(outcomes)
            })?;

            for res in batch_outcomes {
                match res {
                    Ok((SingleFileOutcome::Added, _)) => report.added += 1,
                    Ok((SingleFileOutcome::Modified, _)) => report.modified += 1,
                    Ok((SingleFileOutcome::Unchanged, _)) => report.skipped += 1,
                    Ok((SingleFileOutcome::Failed, reason)) => {
                        report.failed += 1;
                        if report.last_error.is_none() {
                            report.last_error =
                                Some(reason.unwrap_or_else(|| "PARSE_FAILED".to_string()));
                        }
                    }
                    Ok((SingleFileOutcome::Removed, _)) => {}
                    Err(err) if err.code == ErrorCode::DiskFull => return Err(err),
                    Err(err) => {
                        report.failed += 1;
                        if report.last_error.is_none() {
                            report.last_error = Some(err.code.as_str().to_string());
                        }
                    }
                }
            }
        } else {
            for (_, _, work) in prepared_batch {
                match work {
                    PreparedFileWork::Unchanged => report.skipped += 1,
                    PreparedFileWork::Err(err) if err.code == ErrorCode::DiskFull => {
                        return Err(err);
                    }
                    PreparedFileWork::Err(err) => {
                        report.failed += 1;
                        if report.last_error.is_none() {
                            report.last_error = Some(err.code.as_str().to_string());
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Only delete vanished DB records after a complete, reachable directory walk.
    if walk_complete {
        let vanished_ids: Vec<Id> = existing_by_key
            .iter()
            .filter(|(rel_key, _)| !seen_rel_keys.contains(*rel_key))
            .map(|(_, rec)| rec.id)
            .collect();
        if !vanished_ids.is_empty() {
            let removed = storage.write(|conn| {
                let tx = conn.transaction()?;
                let mut cnt = 0u64;
                {
                    let mut del_fts = tx.prepare_cached(
                        "DELETE FROM topics_fts WHERE rowid IN (SELECT id FROM topics WHERE file_id = ?1)",
                    )?;
                    let mut del_file = tx.prepare_cached("DELETE FROM files WHERE id = ?1")?;
                    for fid in &vanished_ids {
                        del_fts.execute(params![fid])?;
                        if del_file.execute(params![fid])? > 0 {
                            cnt += 1;
                        }
                    }
                }
                tx.commit()?;
                Ok(cnt)
            })?;
            report.removed += removed;
        }
    } else {
        tracing::warn!(
            stage = "scan_cleanup",
            dir_id = dir_id,
            walk_errors = walk_errors,
            "skipped vanished-file deletion because directory walk was incomplete"
        );
    }

    storage.write(|conn| {
        set_directory_state(conn, dir_id, DirectoryState::Watching)?;
        Ok(())
    })?;

    emit_idle(total, total);

    Ok(report)
}

/// Processes a single file change or removal on disk (used by both scanner and watcher).
pub fn index_file_path(
    storage: &Storage,
    dir_id: Id,
    root: &Path,
    full_path: &Path,
    config: &ScannerConfig,
) -> Result<SingleFileOutcome, AppError> {
    let (outcome, _) = index_file_path_detailed(storage, dir_id, root, full_path, config)?;
    Ok(outcome)
}

/// Same as `index_file_path`, additionally returning the sanitized reason code on `Failed`.
pub fn index_file_path_detailed(
    storage: &Storage,
    dir_id: Id,
    root: &Path,
    full_path: &Path,
    config: &ScannerConfig,
) -> Result<(SingleFileOutcome, Option<String>), AppError> {
    let Some((_, rel_key, _, _, _)) = compute_rel_parts(root, full_path) else {
        return Ok((SingleFileOutcome::Unchanged, None));
    };
    let existing = storage.read(|conn| get_file_by_key(conn, dir_id, &rel_key))?;

    match prepare_file_work(dir_id, root, full_path, existing.as_ref(), config) {
        PreparedFileWork::Unchanged => Ok((SingleFileOutcome::Unchanged, None)),
        PreparedFileWork::Remove { file_id } => {
            storage.write(|conn| delete_file(conn, file_id))?;
            Ok((SingleFileOutcome::Removed, None))
        }
        PreparedFileWork::TouchMeta {
            file_id,
            file_size,
            mtime_ms,
        } => {
            storage.write(|conn| {
                conn.prepare_cached(
                    "UPDATE files SET file_size = ?2, mtime_ms = ?3 WHERE id = ?1",
                )?
                .execute(params![file_id, file_size, mtime_ms])?;
                Ok(())
            })?;
            Ok((SingleFileOutcome::Unchanged, None))
        }
        PreparedFileWork::Upsert {
            meta, flattened, ..
        } => {
            let outcome = apply_file_diff(storage, &meta, &flattened)?;
            Ok((
                if outcome.is_new_file {
                    SingleFileOutcome::Added
                } else {
                    SingleFileOutcome::Modified
                },
                None,
            ))
        }
        PreparedFileWork::Failed(payload) => {
            storage.write(|conn| {
                record_file_failure_in_tx(
                    conn,
                    payload.existing.as_ref(),
                    dir_id,
                    &payload.rel_path,
                    &payload.rel_key,
                    &payload.subdir,
                    &payload.file_name,
                    &payload.file_stem,
                    payload.file_size,
                    payload.mtime_ms,
                    &payload.reason_code,
                )
            })?;
            Ok((SingleFileOutcome::Failed, Some(payload.reason_code)))
        }
        PreparedFileWork::Err(err) => Err(err),
    }
}

#[allow(clippy::too_many_arguments)]
fn record_file_failure_in_tx(
    conn: &rusqlite::Connection,
    existing: Option<&FileRecord>,
    dir_id: Id,
    rel_path: &str,
    rel_key: &str,
    subdir: &str,
    file_name: &str,
    file_stem: &str,
    file_size: i64,
    mtime_ms: i64,
    reason_code: &str,
) -> Result<(), AppError> {
    if let Some(rec) = existing {
        if rec.rev > 0 && rec.topic_count > 0 {
            mark_file_status(conn, rec.id, "stale", Some(reason_code))?;
            return Ok(());
        }
    }

    upsert_file(
        conn,
        &UpsertFileInput {
            dir_id,
            rel_path: rel_path.to_string(),
            rel_key: rel_key.to_string(),
            subdir: subdir.to_string(),
            file_name: file_name.to_string(),
            file_stem: file_stem.to_string(),
            file_size,
            mtime_ms,
            file_hash: existing.and_then(|r| r.file_hash.clone()),
            format: existing
                .map(|r| r.format.clone())
                .unwrap_or_else(|| "json".to_string()),
            parser_version: CURRENT_PARSER_VERSION,
            sheet_count: 0,
            topic_count: 0,
            status: "failed".to_string(),
            last_error: Some(reason_code.to_string()),
            excluded: existing.is_some_and(|r| r.excluded),
        },
    )?;
    Ok(())
}
