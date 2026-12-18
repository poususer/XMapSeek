use rusqlite::{params, Connection};

use crate::error::AppError;
use crate::storage::lex::{upsert_topic_lex, TopicLexRecord};

/// Upserts `topics_fts` using `rowid = topic_pk` inside the caller's transaction.
pub fn upsert_fts_terms(conn: &Connection, topic_pk: i64, terms: &str) -> Result<(), AppError> {
    conn.execute("DELETE FROM topics_fts WHERE rowid = ?1", params![topic_pk])?;
    conn.execute(
        "INSERT INTO topics_fts(rowid, terms) VALUES(?1, ?2)",
        params![topic_pk, terms],
    )?;
    Ok(())
}

/// Atomically updates both `topic_lex` and `topics_fts` in a single transaction.
pub fn sync_lex_and_fts_tx(
    conn: &Connection,
    lex: &TopicLexRecord,
    fts_terms: &str,
) -> Result<(), AppError> {
    upsert_topic_lex(conn, lex)?;
    upsert_fts_terms(conn, lex.topic_pk, fts_terms)?;
    Ok(())
}

pub fn delete_fts_rows(conn: &Connection, topic_pks: &[i64]) -> Result<(), AppError> {
    let mut stmt = conn.prepare_cached("DELETE FROM topics_fts WHERE rowid = ?1")?;
    for &pk in topic_pks {
        stmt.execute(params![pk])?;
    }
    Ok(())
}

pub fn query_fts_candidates(
    conn: &Connection,
    match_expr: &str,
    limit: usize,
) -> Result<Vec<i64>, AppError> {
    let mut stmt =
        conn.prepare("SELECT rowid FROM topics_fts WHERE topics_fts MATCH ?1 LIMIT ?2")?;
    let rows = stmt.query_map(params![match_expr, limit as i64], |row| row.get(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
