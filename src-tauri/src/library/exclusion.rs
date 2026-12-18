use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rusqlite::{params, Connection};

use crate::dto::{Capsule, Directory, Exclusion, ExclusionKind, Id};
use crate::error::{AppError, ErrorCode};
use crate::storage::directories::{get_directory, insert_or_get_directory, list_directories};
use crate::storage::exclusions::{
    add_exclusion_and_materialize, is_segment_match, list_exclusions as dao_list_exclusions,
    remove_exclusion_and_materialize,
};

#[cfg(windows)]
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &fs::Metadata) -> bool {
    false
}

/// Validates that `raw_path` points to a real, existing directory (never following symlinks/junctions)
/// and normalizes it into a canonical slash-separated path string.
pub fn normalize_and_validate_dir_path(raw_path: &str) -> Result<String, AppError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid_argument(
            "path",
            "Directory path must not be empty",
        ));
    }

    let path = Path::new(trimmed);
    let sym_meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(AppError::not_found("Directory does not exist"));
        }
        Err(err) => return Err(AppError::from(err)),
    };

    if sym_meta.file_type().is_symlink() || is_reparse_point(&sym_meta) {
        return Err(AppError::invalid_argument(
            "path",
            "Symbolic links and junction points are not supported",
        ));
    }

    if !sym_meta.is_dir() {
        return Err(AppError::invalid_argument(
            "path",
            "Path must point to a directory",
        ));
    }

    let canonical = fs::canonicalize(path)?;
    Ok(normalize_canonical_path(&canonical))
}

pub fn normalize_canonical_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let slashed = stripped.replace('\\', "/");
    // Preserve Windows drive root like "C:/" while trimming trailing slashes on nested paths.
    if slashed.len() > 1 && !slashed.ends_with(":/") && slashed.ends_with('/') {
        slashed.trim_end_matches('/').to_string()
    } else {
        slashed
    }
}

pub fn is_directory_overlap(a: &str, b: &str) -> bool {
    let a_key = a.trim_end_matches('/').to_lowercase();
    let b_key = b.trim_end_matches('/').to_lowercase();
    is_segment_match(&a_key, &b_key) || is_segment_match(&b_key, &a_key)
}

/// Adds a managed directory idempotently, rejecting overlapping ancestor/descendant roots.
/// Returns `(Directory, newly_created)`.
pub fn add_directory_checked(
    conn: &Connection,
    raw_path: &str,
    alias: Option<&str>,
) -> Result<(Directory, bool), AppError> {
    let normalized = normalize_and_validate_dir_path(raw_path)?;
    let norm_key = normalized.trim_end_matches('/').to_lowercase();

    let existing_dirs = list_directories(conn)?;
    for existing in &existing_dirs {
        let ex_key = existing.path.trim_end_matches('/').to_lowercase();
        if ex_key == norm_key {
            return Ok((existing.clone(), false));
        }
        if is_directory_overlap(&existing.path, &normalized) {
            return Err(AppError::new(
                ErrorCode::DirectoryOverlap,
                "Directory overlaps with an existing managed directory",
            ));
        }
    }

    let clean_alias = alias.map(str::trim).filter(|s| !s.is_empty());
    let dir = insert_or_get_directory(conn, &normalized, clean_alias)?;
    Ok((dir, true))
}

/// Lists first-level directory capsules (`subdir == ""` represents root-direct files).
pub fn list_directory_capsules(
    conn: &Connection,
    dir_id: Option<Id>,
) -> Result<Vec<Capsule>, AppError> {
    let target_dirs: Vec<Directory> = if let Some(did) = dir_id {
        let dir =
            get_directory(conn, did)?.ok_or_else(|| AppError::not_found("Directory not found"))?;
        vec![dir]
    } else {
        list_directories(conn)?
            .into_iter()
            .filter(|d| d.enabled)
            .collect()
    };

    let mut capsules = Vec::new();
    for dir in target_dirs {
        let mut ex_stmt =
            conn.prepare("SELECT rel_key FROM exclusions WHERE dir_id = ?1 AND kind = 'dir'")?;
        let excluded_subdirs: Vec<String> = ex_stmt
            .query_map(params![dir.id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;

        let mut file_stmt = conn.prepare("SELECT subdir, rel_path FROM files WHERE dir_id = ?1")?;
        let rows = file_stmt.query_map(params![dir.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;

        let mut grouped: BTreeMap<String, (String, i64)> = BTreeMap::new();
        for row in rows {
            let (subdir_key, rel_path) = row?;
            let display = if subdir_key.is_empty() {
                "根目录文件".to_string()
            } else {
                rel_path
                    .split('/')
                    .next()
                    .unwrap_or(&subdir_key)
                    .to_string()
            };
            grouped
                .entry(subdir_key)
                .and_modify(|(_, count)| *count += 1)
                .or_insert((display, 1));
        }

        for (subdir, (display_name, file_count)) in grouped {
            let excluded = !subdir.is_empty() && excluded_subdirs.iter().any(|k| k == &subdir);
            capsules.push(Capsule {
                dir_id: dir.id,
                subdir,
                display_name,
                file_count,
                excluded,
            });
        }
    }

    Ok(capsules)
}

#[derive(Debug, Clone)]
pub struct ExclusionChange {
    pub exclusion: Exclusion,
    pub affected_files: u64,
    pub pending_embed_topics: u64,
}

pub fn add_exclusion(
    conn: &mut Connection,
    dir_id: Id,
    kind: ExclusionKind,
    rel_path: &str,
) -> Result<ExclusionChange, AppError> {
    if rel_path.trim().is_empty() {
        return Err(AppError::invalid_argument(
            "relPath",
            "Root-level files cannot be excluded as a directory",
        ));
    }
    let before_excluded = count_excluded_files(conn, dir_id)?;
    let exclusion = add_exclusion_and_materialize(conn, dir_id, kind, rel_path)?;
    let after_excluded = count_excluded_files(conn, dir_id)?;
    let newly_excluded = after_excluded.saturating_sub(before_excluded);

    Ok(ExclusionChange {
        exclusion,
        affected_files: newly_excluded,
        pending_embed_topics: 0,
    })
}

pub fn remove_exclusion(
    conn: &mut Connection,
    exclusion_id: Id,
) -> Result<Option<ExclusionChange>, AppError> {
    let existing = dao_list_exclusions(conn, None)?
        .into_iter()
        .find(|e| e.id == exclusion_id);
    let Some(ex_meta) = existing else {
        return Ok(None);
    };

    let before_excluded = count_excluded_files(conn, ex_meta.dir_id)?;
    let Some(removed) = remove_exclusion_and_materialize(conn, exclusion_id)? else {
        return Ok(None);
    };
    let after_excluded = count_excluded_files(conn, removed.dir_id)?;
    let restored_files = before_excluded.saturating_sub(after_excluded);
    let pending_embed_topics = count_pending_topics_for_dir(conn, removed.dir_id)?;

    Ok(Some(ExclusionChange {
        exclusion: removed,
        affected_files: restored_files,
        pending_embed_topics,
    }))
}

fn count_excluded_files(conn: &Connection, dir_id: Id) -> Result<u64, AppError> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM files WHERE dir_id = ?1 AND excluded = 1",
        params![dir_id],
        |r| r.get(0),
    )?;
    Ok(count.max(0) as u64)
}

/// Counts topics in `dir_id` that need embedding under the active model (if any).
pub fn count_pending_topics_for_dir(conn: &Connection, dir_id: Id) -> Result<u64, AppError> {
    let active_model: Option<String> = conn
        .query_row(
            "SELECT model_id FROM model_registry WHERE is_active = 1 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok();
    let Some(model_id) = active_model else {
        return Ok(0);
    };
    let count: i64 = conn.query_row(
        "SELECT COUNT(*)
         FROM topics t
         JOIN files f ON f.id = t.file_id
         LEFT JOIN embeddings e ON e.topic_pk = t.id AND e.model_id = ?2
         WHERE f.dir_id = ?1
           AND f.excluded = 0
           AND f.status != 'failed'
           AND (e.topic_pk IS NULL OR e.embed_hash != t.embed_hash)",
        params![dir_id, model_id],
        |r| r.get(0),
    )?;
    Ok(count.max(0) as u64)
}
