use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{Directory, DirectoryState, Id};
use crate::error::AppError;

pub fn state_to_str(state: DirectoryState) -> &'static str {
    match state {
        DirectoryState::Scanning => "scanning",
        DirectoryState::Watching => "watching",
        DirectoryState::Offline => "offline",
    }
}

pub fn str_to_state(raw: &str) -> DirectoryState {
    match raw {
        "watching" => DirectoryState::Watching,
        "offline" => DirectoryState::Offline,
        _ => DirectoryState::Scanning,
    }
}

pub fn insert_or_get_directory(
    conn: &Connection,
    path: &str,
    alias: Option<&str>,
) -> Result<Directory, AppError> {
    if let Some(existing) = get_directory_by_path(conn, path)? {
        return Ok(existing);
    }

    conn.execute(
        "INSERT INTO directories(path, alias, enabled, state) VALUES(?1, ?2, 1, 'scanning')",
        params![path, alias],
    )?;
    let id = conn.last_insert_rowid();
    get_directory(conn, id)?.ok_or_else(|| AppError::internal("Inserted directory missing"))
}

pub fn get_directory(conn: &Connection, id: Id) -> Result<Option<Directory>, AppError> {
    conn.query_row(
        "SELECT d.id, d.path, d.alias, d.enabled, d.state,
                (SELECT COUNT(*) FROM files f WHERE f.dir_id = d.id AND f.excluded = 0) AS file_count
         FROM directories d
         WHERE d.id = ?1",
        params![id],
        map_directory_row,
    )
    .optional()
    .map_err(AppError::from)
}

pub fn get_directory_by_path(conn: &Connection, path: &str) -> Result<Option<Directory>, AppError> {
    conn.query_row(
        "SELECT d.id, d.path, d.alias, d.enabled, d.state,
                (SELECT COUNT(*) FROM files f WHERE f.dir_id = d.id AND f.excluded = 0) AS file_count
         FROM directories d
         WHERE d.path = ?1",
        params![path],
        map_directory_row,
    )
    .optional()
    .map_err(AppError::from)
}

pub fn list_directories(conn: &Connection) -> Result<Vec<Directory>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.path, d.alias, d.enabled, d.state,
                (SELECT COUNT(*) FROM files f WHERE f.dir_id = d.id AND f.excluded = 0) AS file_count
         FROM directories d
         ORDER BY d.id ASC",
    )?;
    let rows = stmt.query_map([], map_directory_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn set_directory_enabled(conn: &Connection, id: Id, enabled: bool) -> Result<bool, AppError> {
    let changed = conn.execute(
        "UPDATE directories SET enabled = ?2 WHERE id = ?1",
        params![id, if enabled { 1 } else { 0 }],
    )?;
    Ok(changed > 0)
}

pub fn set_directory_state(
    conn: &Connection,
    id: Id,
    state: DirectoryState,
) -> Result<bool, AppError> {
    let changed = conn.execute(
        "UPDATE directories SET state = ?2 WHERE id = ?1",
        params![id, state_to_str(state)],
    )?;
    Ok(changed > 0)
}

/// Deletes a directory and all cascaded files/topics/embeddings/exclusions,
/// explicitly cleaning `topics_fts` in the same transaction first.
pub fn delete_directory(conn: &mut Connection, id: Id) -> Result<bool, AppError> {
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM topics_fts
         WHERE rowid IN (
             SELECT t.id FROM topics t
             JOIN files f ON t.file_id = f.id
             WHERE f.dir_id = ?1
         )",
        params![id],
    )?;
    let changed = tx.execute("DELETE FROM directories WHERE id = ?1", params![id])?;
    tx.commit()?;
    Ok(changed > 0)
}

fn map_directory_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Directory> {
    let enabled_int: i64 = row.get(3)?;
    let state_str: String = row.get(4)?;
    Ok(Directory {
        id: row.get(0)?,
        path: row.get(1)?,
        alias: row.get(2)?,
        enabled: enabled_int != 0,
        state: str_to_state(&state_str),
        file_count: row.get(5)?,
    })
}
