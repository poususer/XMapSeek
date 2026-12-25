use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::Id;
use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    pub id: Id,
    pub dir_id: Id,
    pub rel_path: String,
    pub rel_key: String,
    pub subdir: String,
    pub file_name: String,
    pub file_stem: String,
    pub file_size: i64,
    pub mtime_ms: i64,
    pub file_hash: Option<String>,
    pub format: String,
    pub parser_version: i32,
    pub sheet_count: i64,
    pub topic_count: i64,
    pub status: String,
    pub last_error: Option<String>,
    pub excluded: bool,
    pub rev: i64,
    pub last_indexed_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpsertFileInput {
    pub dir_id: Id,
    pub rel_path: String,
    pub rel_key: String,
    pub subdir: String,
    pub file_name: String,
    pub file_stem: String,
    pub file_size: i64,
    pub mtime_ms: i64,
    pub file_hash: Option<String>,
    pub format: String,
    pub parser_version: i32,
    pub sheet_count: i64,
    pub topic_count: i64,
    pub status: String,
    pub last_error: Option<String>,
    pub excluded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleFileMeta {
    pub id: Id,
    pub rev: i64,
}

/// Verifies `file_id` exists, is not excluded, and belongs to an enabled, online directory.
pub fn require_visible_online_file(
    conn: &Connection,
    file_id: Id,
) -> Result<VisibleFileMeta, AppError> {
    let mut stmt = conn.prepare_cached(
        "SELECT f.id, f.rev, f.excluded, d.enabled, d.state
         FROM files f
         JOIN directories d ON d.id = f.dir_id
         WHERE f.id = ?1",
    )?;
    let row = stmt
        .query_row(params![file_id], |r| {
            Ok((
                r.get::<_, Id>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .optional()?;

    let Some((id, rev, excluded, enabled, dir_state)) = row else {
        return Err(AppError::not_found("File not found"));
    };
    if excluded != 0 || enabled == 0 || dir_state == "offline" {
        return Err(AppError::not_found("File is excluded or offline"));
    }
    Ok(VisibleFileMeta { id, rev })
}

pub fn upsert_file(conn: &Connection, input: &UpsertFileInput) -> Result<FileRecord, AppError> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO files(
            dir_id, rel_path, rel_key, subdir, file_name, file_stem,
            file_size, mtime_ms, file_hash, format, parser_version,
            sheet_count, topic_count, status, last_error, excluded,
            rev, last_indexed_at
         ) VALUES(
            ?1, ?2, ?3, ?4, ?5, ?6,
            ?7, ?8, ?9, ?10, ?11,
            ?12, ?13, ?14, ?15, ?16,
            1, datetime('now')
         )
         ON CONFLICT(dir_id, rel_key) DO UPDATE SET
            rel_path = excluded.rel_path,
            subdir = excluded.subdir,
            file_name = excluded.file_name,
            file_stem = excluded.file_stem,
            file_size = excluded.file_size,
            mtime_ms = excluded.mtime_ms,
            file_hash = excluded.file_hash,
            format = excluded.format,
            parser_version = excluded.parser_version,
            sheet_count = excluded.sheet_count,
            topic_count = excluded.topic_count,
            status = excluded.status,
            last_error = excluded.last_error,
            excluded = excluded.excluded,
            rev = files.rev + 1,
            last_indexed_at = datetime('now')",
    )?;
    stmt.execute(params![
        input.dir_id,
        input.rel_path,
        input.rel_key,
        input.subdir,
        input.file_name,
        input.file_stem,
        input.file_size,
        input.mtime_ms,
        input.file_hash,
        input.format,
        input.parser_version,
        input.sheet_count,
        input.topic_count,
        input.status,
        input.last_error,
        if input.excluded { 1 } else { 0 },
    ])?;

    get_file_by_key(conn, input.dir_id, &input.rel_key)?
        .ok_or_else(|| AppError::internal("Upserted file missing"))
}

pub fn get_file(conn: &Connection, file_id: Id) -> Result<Option<FileRecord>, AppError> {
    conn.query_row(
        "SELECT id, dir_id, rel_path, rel_key, subdir, file_name, file_stem,
                file_size, mtime_ms, file_hash, format, parser_version,
                sheet_count, topic_count, status, last_error, excluded, rev, last_indexed_at
         FROM files WHERE id = ?1",
        params![file_id],
        map_file_row,
    )
    .optional()
    .map_err(AppError::from)
}

pub fn get_file_by_key(
    conn: &Connection,
    dir_id: Id,
    rel_key: &str,
) -> Result<Option<FileRecord>, AppError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, dir_id, rel_path, rel_key, subdir, file_name, file_stem,
                file_size, mtime_ms, file_hash, format, parser_version,
                sheet_count, topic_count, status, last_error, excluded, rev, last_indexed_at
         FROM files WHERE dir_id = ?1 AND rel_key = ?2",
    )?;
    stmt.query_row(params![dir_id, rel_key], map_file_row)
        .optional()
        .map_err(AppError::from)
}

pub fn list_files_by_dir(conn: &Connection, dir_id: Id) -> Result<Vec<FileRecord>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, dir_id, rel_path, rel_key, subdir, file_name, file_stem,
                file_size, mtime_ms, file_hash, format, parser_version,
                sheet_count, topic_count, status, last_error, excluded, rev, last_indexed_at
         FROM files WHERE dir_id = ?1 ORDER BY rel_key ASC",
    )?;
    let rows = stmt.query_map(params![dir_id], map_file_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn mark_file_status(
    conn: &Connection,
    file_id: Id,
    status: &str,
    last_error: Option<&str>,
) -> Result<bool, AppError> {
    let changed = conn.execute(
        "UPDATE files SET status = ?2, last_error = ?3 WHERE id = ?1",
        params![file_id, status, last_error],
    )?;
    Ok(changed > 0)
}

pub fn delete_file(conn: &mut Connection, file_id: Id) -> Result<bool, AppError> {
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM topics_fts
         WHERE rowid IN (SELECT id FROM topics WHERE file_id = ?1)",
        params![file_id],
    )?;
    let changed = tx.execute("DELETE FROM files WHERE id = ?1", params![file_id])?;
    tx.commit()?;
    Ok(changed > 0)
}

fn map_file_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FileRecord> {
    let excluded_int: i64 = row.get(16)?;
    Ok(FileRecord {
        id: row.get(0)?,
        dir_id: row.get(1)?,
        rel_path: row.get(2)?,
        rel_key: row.get(3)?,
        subdir: row.get(4)?,
        file_name: row.get(5)?,
        file_stem: row.get(6)?,
        file_size: row.get(7)?,
        mtime_ms: row.get(8)?,
        file_hash: row.get(9)?,
        format: row.get(10)?,
        parser_version: row.get(11)?,
        sheet_count: row.get(12)?,
        topic_count: row.get(13)?,
        status: row.get(14)?,
        last_error: row.get(15)?,
        excluded: excluded_int != 0,
        rev: row.get(17)?,
        last_indexed_at: row.get(18)?,
    })
}
