use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{Exclusion, ExclusionKind, Id};
use crate::error::{AppError, ErrorCode};

fn kind_to_str(kind: ExclusionKind) -> &'static str {
    match kind {
        ExclusionKind::Dir => "dir",
        ExclusionKind::File => "file",
    }
}

fn str_to_kind(raw: &str) -> ExclusionKind {
    match raw {
        "dir" => ExclusionKind::Dir,
        _ => ExclusionKind::File,
    }
}

pub fn normalize_rel_path(rel_path: &str) -> Result<(String, String), AppError> {
    let replaced = rel_path.trim().replace('\\', "/");
    let segments: Vec<&str> = replaced
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if segments.is_empty() || segments.contains(&"..") {
        return Err(AppError::with_field(
            ErrorCode::InvalidArgument,
            "relPath",
            "Invalid relative exclusion path",
        ));
    }
    let clean = segments.join("/");
    let key = clean.to_lowercase();
    Ok((clean, key))
}

pub fn is_segment_match(dir_prefix_key: &str, file_rel_key: &str) -> bool {
    if file_rel_key == dir_prefix_key {
        return true;
    }
    file_rel_key
        .strip_prefix(dir_prefix_key)
        .is_some_and(|rest| rest.starts_with('/'))
}

pub fn add_exclusion_and_materialize(
    conn: &mut Connection,
    dir_id: Id,
    kind: ExclusionKind,
    rel_path: &str,
) -> Result<Exclusion, AppError> {
    let dir_exists: Option<i64> = conn
        .query_row(
            "SELECT id FROM directories WHERE id = ?1",
            params![dir_id],
            |row| row.get(0),
        )
        .optional()?;
    if dir_exists.is_none() {
        return Err(AppError::not_found("Directory not found"));
    }

    let (clean_path, rel_key) = normalize_rel_path(rel_path)?;
    let kind_str = kind_to_str(kind);

    let tx = conn.transaction()?;
    let existing = tx
        .query_row(
            "SELECT id, dir_id, kind, rel_path FROM exclusions
             WHERE dir_id = ?1 AND kind = ?2 AND rel_key = ?3",
            params![dir_id, kind_str, rel_key],
            map_exclusion_row,
        )
        .optional()?;

    let exclusion = if let Some(ex) = existing {
        ex
    } else {
        tx.execute(
            "INSERT INTO exclusions(dir_id, kind, rel_path, rel_key) VALUES(?1, ?2, ?3, ?4)",
            params![dir_id, kind_str, clean_path, rel_key],
        )?;
        let id = tx.last_insert_rowid();
        tx.query_row(
            "SELECT id, dir_id, kind, rel_path FROM exclusions WHERE id = ?1",
            params![id],
            map_exclusion_row,
        )?
    };

    materialize_dir_exclusions_tx(&tx, dir_id)?;
    tx.commit()?;
    Ok(exclusion)
}

pub fn remove_exclusion_and_materialize(
    conn: &mut Connection,
    exclusion_id: Id,
) -> Result<Option<Exclusion>, AppError> {
    let tx = conn.transaction()?;
    let existing = tx
        .query_row(
            "SELECT id, dir_id, kind, rel_path FROM exclusions WHERE id = ?1",
            params![exclusion_id],
            map_exclusion_row,
        )
        .optional()?;

    if let Some(ref ex) = existing {
        tx.execute(
            "DELETE FROM exclusions WHERE id = ?1",
            params![exclusion_id],
        )?;
        materialize_dir_exclusions_tx(&tx, ex.dir_id)?;
    }
    tx.commit()?;
    Ok(existing)
}

pub fn list_exclusions(conn: &Connection, dir_id: Option<Id>) -> Result<Vec<Exclusion>, AppError> {
    let mut out = Vec::new();
    if let Some(did) = dir_id {
        let mut stmt = conn.prepare(
            "SELECT id, dir_id, kind, rel_path FROM exclusions WHERE dir_id = ?1 ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![did], map_exclusion_row)?;
        for row in rows {
            out.push(row?);
        }
    } else {
        let mut stmt =
            conn.prepare("SELECT id, dir_id, kind, rel_path FROM exclusions ORDER BY id ASC")?;
        let rows = stmt.query_map([], map_exclusion_row)?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

/// Recomputes `files.excluded` for all files in `dir_id` inside an active transaction.
pub fn materialize_dir_exclusions_tx(conn: &Connection, dir_id: Id) -> Result<(), AppError> {
    let mut ex_stmt = conn.prepare("SELECT kind, rel_key FROM exclusions WHERE dir_id = ?1")?;
    let rules: Vec<(String, String)> = ex_stmt
        .query_map(params![dir_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;

    let mut file_stmt =
        conn.prepare("SELECT id, rel_key, excluded FROM files WHERE dir_id = ?1")?;
    let files: Vec<(Id, String, i64)> = file_stmt
        .query_map(params![dir_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut update_stmt = conn.prepare_cached("UPDATE files SET excluded = ?2 WHERE id = ?1")?;

    for (file_id, file_key, current_excluded) in files {
        let should_exclude = rules.iter().any(|(kind, ex_key)| {
            if kind == "file" {
                file_key == *ex_key
            } else {
                is_segment_match(ex_key, &file_key)
            }
        });
        let target_flag = if should_exclude { 1 } else { 0 };
        if current_excluded != target_flag {
            update_stmt.execute(params![file_id, target_flag])?;
        }
    }
    Ok(())
}

fn map_exclusion_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Exclusion> {
    let kind_str: String = row.get(2)?;
    Ok(Exclusion {
        id: row.get(0)?,
        dir_id: row.get(1)?,
        kind: str_to_kind(&kind_str),
        rel_path: row.get(3)?,
    })
}
