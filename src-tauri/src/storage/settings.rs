use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{SemanticConfig, Settings};
use crate::error::AppError;

const KEY_SHORTCUT: &str = "shortcut";
const KEY_LOCATE_ENABLED: &str = "locate_enabled";
pub const KEY_SCANNING_PAUSED_REASON: &str = "scanning_paused_reason";
pub const KEY_SEMANTIC_CONFIG: &str = "semantic_config";
pub const KEY_CONFIG_BACKUP_STALE: &str = "config_backup_stale";

pub fn get_semantic_config(conn: &Connection) -> Result<Option<SemanticConfig>, AppError> {
    match get_setting(conn, KEY_SEMANTIC_CONFIG)? {
        Some(json) => {
            let parsed: SemanticConfig = serde_json::from_str(&json)?;
            Ok(Some(parsed))
        }
        None => Ok(None),
    }
}

pub fn set_semantic_config(conn: &Connection, config: &SemanticConfig) -> Result<(), AppError> {
    let json = serde_json::to_string(config)?;
    set_setting(conn, KEY_SEMANTIC_CONFIG, &json)
}

pub fn get_config_backup_stale(conn: &Connection) -> Result<bool, AppError> {
    Ok(get_setting(conn, KEY_CONFIG_BACKUP_STALE)?
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false))
}

pub fn set_config_backup_stale(conn: &Connection, stale: bool) -> Result<(), AppError> {
    if stale {
        set_setting(conn, KEY_CONFIG_BACKUP_STALE, "true")
    } else {
        conn.execute(
            "DELETE FROM settings WHERE key = ?1",
            params![KEY_CONFIG_BACKUP_STALE],
        )?;
        Ok(())
    }
}

pub fn get_scanning_paused_reason(conn: &Connection) -> Result<Option<String>, AppError> {
    Ok(get_setting(conn, KEY_SCANNING_PAUSED_REASON)?
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty()))
}

pub fn set_scanning_paused_reason(conn: &Connection, reason: Option<&str>) -> Result<(), AppError> {
    match reason.map(str::trim).filter(|s| !s.is_empty()) {
        Some(r) => set_setting(conn, KEY_SCANNING_PAUSED_REASON, r),
        None => {
            conn.execute(
                "DELETE FROM settings WHERE key = ?1",
                params![KEY_SCANNING_PAUSED_REASON],
            )?;
            Ok(())
        }
    }
}

pub fn get_settings(conn: &Connection) -> Result<Settings, AppError> {
    let defaults = Settings::default();
    let shortcut = get_setting(conn, KEY_SHORTCUT)?.unwrap_or(defaults.shortcut);
    let locate_enabled = get_setting(conn, KEY_LOCATE_ENABLED)?
        .map(|v| v == "true" || v == "1")
        .unwrap_or(defaults.locate_enabled);

    Ok(Settings {
        shortcut,
        locate_enabled,
    })
}

pub fn update_settings(conn: &mut Connection, settings: &Settings) -> Result<(), AppError> {
    let tx = conn.transaction()?;
    upsert_setting_tx(&tx, KEY_SHORTCUT, &settings.shortcut)?;
    upsert_setting_tx(
        &tx,
        KEY_LOCATE_ENABLED,
        if settings.locate_enabled {
            "true"
        } else {
            "false"
        },
    )?;
    tx.commit()?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>, AppError> {
    let val = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    Ok(val)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<(), AppError> {
    upsert_setting_tx(conn, key, value)
}

fn upsert_setting_tx(conn: &Connection, key: &str, value: &str) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}
