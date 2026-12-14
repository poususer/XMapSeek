use rusqlite::{params, Connection, OptionalExtension};

use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRegistryRecord {
    pub model_id: String,
    pub kind: String,
    pub tier: Option<String>,
    pub display_name: String,
    pub dim: i32,
    pub schema_version: i32,
    pub config_json: String,
    pub is_active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct UpsertModelInput {
    pub model_id: String,
    pub kind: String,
    pub tier: Option<String>,
    pub display_name: String,
    pub dim: i32,
    pub schema_version: i32,
    pub config_json: String,
    pub is_active: bool,
}

pub fn upsert_model(conn: &mut Connection, input: &UpsertModelInput) -> Result<(), AppError> {
    let tx = conn.transaction()?;
    if input.is_active {
        tx.execute("UPDATE model_registry SET is_active = 0", [])?;
    }
    tx.execute(
        "INSERT INTO model_registry(
            model_id, kind, tier, display_name, dim, schema_version, config_json, is_active
         ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(model_id) DO UPDATE SET
            kind = excluded.kind,
            tier = excluded.tier,
            display_name = excluded.display_name,
            dim = excluded.dim,
            schema_version = excluded.schema_version,
            config_json = excluded.config_json,
            is_active = excluded.is_active",
        params![
            input.model_id,
            input.kind,
            input.tier,
            input.display_name,
            input.dim,
            input.schema_version,
            input.config_json,
            if input.is_active { 1 } else { 0 },
        ],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn set_active_model(conn: &mut Connection, model_id: Option<&str>) -> Result<bool, AppError> {
    let tx = conn.transaction()?;
    tx.execute("UPDATE model_registry SET is_active = 0", [])?;
    let found = if let Some(id) = model_id {
        tx.execute(
            "UPDATE model_registry SET is_active = 1 WHERE model_id = ?1",
            params![id],
        )? > 0
    } else {
        true
    };
    tx.commit()?;
    Ok(found)
}

pub fn get_active_model(conn: &Connection) -> Result<Option<ModelRegistryRecord>, AppError> {
    conn.query_row(
        "SELECT model_id, kind, tier, display_name, dim, schema_version, config_json, is_active, created_at
         FROM model_registry WHERE is_active = 1 LIMIT 1",
        [],
        map_model_row,
    )
    .optional()
    .map_err(AppError::from)
}

pub fn list_models(conn: &Connection) -> Result<Vec<ModelRegistryRecord>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT model_id, kind, tier, display_name, dim, schema_version, config_json, is_active, created_at
         FROM model_registry ORDER BY created_at ASC, model_id ASC",
    )?;
    let rows = stmt.query_map([], map_model_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn map_model_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ModelRegistryRecord> {
    let active_int: i64 = row.get(7)?;
    Ok(ModelRegistryRecord {
        model_id: row.get(0)?,
        kind: row.get(1)?,
        tier: row.get(2)?,
        display_name: row.get(3)?,
        dim: row.get(4)?,
        schema_version: row.get(5)?,
        config_json: row.get(6)?,
        is_active: active_int != 0,
        created_at: row.get(8)?,
    })
}
