use std::fs;
use std::path::Path;

use rusqlite::Connection;

use crate::error::{AppError, ErrorCode};

pub const SCHEMA_VERSION: i32 = 1;

const DDL_V1: &str = r#"
CREATE TABLE IF NOT EXISTS directories (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  path TEXT NOT NULL UNIQUE,
  alias TEXT,
  enabled INTEGER NOT NULL DEFAULT 1,
  state TEXT NOT NULL DEFAULT 'scanning',
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  dir_id INTEGER NOT NULL REFERENCES directories(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  rel_key TEXT NOT NULL,
  subdir TEXT NOT NULL DEFAULT '',
  file_name TEXT NOT NULL,
  file_stem TEXT NOT NULL,
  file_size INTEGER NOT NULL DEFAULT 0,
  mtime_ms INTEGER NOT NULL DEFAULT 0,
  file_hash TEXT,
  format TEXT NOT NULL DEFAULT 'json',
  parser_version INTEGER NOT NULL DEFAULT 1,
  sheet_count INTEGER NOT NULL DEFAULT 0,
  topic_count INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'ok',
  last_error TEXT,
  excluded INTEGER NOT NULL DEFAULT 0,
  rev INTEGER NOT NULL DEFAULT 0,
  last_indexed_at TEXT,
  UNIQUE(dir_id, rel_key)
);
CREATE INDEX IF NOT EXISTS idx_files_dir_subdir ON files(dir_id, subdir);

CREATE TABLE IF NOT EXISTS topics (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  topic_id TEXT NOT NULL,
  parent_topic_id TEXT,
  sheet_id TEXT NOT NULL,
  sheet_title TEXT NOT NULL DEFAULT '',
  sheet_ordinal INTEGER NOT NULL DEFAULT 0,
  kind TEXT NOT NULL DEFAULT 'attached',
  title TEXT NOT NULL,
  notes_plain TEXT NOT NULL DEFAULT '',
  labels_json TEXT NOT NULL DEFAULT '[]',
  depth INTEGER NOT NULL DEFAULT 0,
  sort_order INTEGER NOT NULL DEFAULT 0,
  breadcrumb TEXT NOT NULL DEFAULT '',
  lex_hash TEXT NOT NULL,
  embed_hash TEXT NOT NULL,
  UNIQUE(file_id, topic_id)
);
CREATE INDEX IF NOT EXISTS idx_topics_file_parent ON topics(file_id, parent_topic_id, sort_order);

CREATE TABLE IF NOT EXISTS topic_lex (
  topic_pk INTEGER PRIMARY KEY REFERENCES topics(id) ON DELETE CASCADE,
  title_fold TEXT NOT NULL,
  notes_fold TEXT NOT NULL,
  labels_fold TEXT NOT NULL,
  pinyin_full TEXT NOT NULL DEFAULT '',
  pinyin_init TEXT NOT NULL DEFAULT '',
  lex_version INTEGER NOT NULL DEFAULT 1
);

CREATE VIRTUAL TABLE IF NOT EXISTS topics_fts USING fts5(terms, tokenize='ascii', detail='none');

CREATE TABLE IF NOT EXISTS exclusions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  dir_id INTEGER NOT NULL REFERENCES directories(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('dir','file')),
  rel_path TEXT NOT NULL,
  rel_key TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  UNIQUE(dir_id, kind, rel_key)
);

CREATE TABLE IF NOT EXISTS embeddings (
  topic_pk INTEGER NOT NULL REFERENCES topics(id) ON DELETE CASCADE,
  model_id TEXT NOT NULL,
  embed_hash TEXT NOT NULL,
  dim INTEGER NOT NULL,
  vec BLOB NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  PRIMARY KEY (topic_pk, model_id)
);
CREATE INDEX IF NOT EXISTS idx_embeddings_model ON embeddings(model_id);

CREATE TABLE IF NOT EXISTS model_registry (
  model_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('onnx','ollama','openai')),
  tier TEXT,
  display_name TEXT NOT NULL,
  dim INTEGER NOT NULL,
  schema_version INTEGER NOT NULL DEFAULT 1,
  config_json TEXT NOT NULL DEFAULT '{}',
  is_active INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
"#;

pub fn configure_connection(conn: &Connection, read_only: bool) -> Result<(), AppError> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -16384;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 67108864;",
    )?;
    if read_only {
        conn.execute_batch("PRAGMA query_only = ON;")?;
    } else {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
    }
    Ok(())
}

pub fn user_version(conn: &Connection) -> Result<i32, AppError> {
    let version: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    Ok(version)
}

pub fn migrate(conn: &mut Connection, db_path: Option<&Path>) -> Result<(), AppError> {
    let current = user_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(AppError::new(
            ErrorCode::VersionMismatch,
            format!("Database schema v{current} is newer than supported v{SCHEMA_VERSION}"),
        ));
    }
    if current == SCHEMA_VERSION {
        return Ok(());
    }

    if current > 0 {
        if let Some(path) = db_path {
            if path.exists() {
                let backup = path.with_extension(format!("db.bak-v{current}"));
                fs::copy(path, backup)?;
            }
        }
    }

    let tx = conn.transaction()?;
    if current < 1 {
        tx.execute_batch(DDL_V1)?;
        tx.execute_batch("PRAGMA user_version = 1;")?;
    }
    tx.commit()?;
    Ok(())
}
