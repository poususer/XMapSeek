use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{AppError, ErrorCode};

#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingRecord {
    pub topic_pk: i64,
    pub model_id: String,
    pub embed_hash: String,
    pub dim: i32,
    pub vec: Vec<f32>,
}

pub fn encode_f32_le(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for &v in vec {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes
}

pub fn decode_f32_le(bytes: &[u8]) -> Result<Vec<f32>, AppError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(AppError::new(
            ErrorCode::Internal,
            "Corrupt embedding blob length",
        ));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&c| f32::from_le_bytes(c))
        .collect())
}

/// Persists an embedding only if `topics.embed_hash` still matches and the file is not excluded.
pub fn upsert_embedding_if_fresh(
    conn: &mut Connection,
    topic_pk: i64,
    model_id: &str,
    embed_hash: &str,
    vec: &[f32],
) -> Result<bool, AppError> {
    let tx = conn.transaction()?;
    let current: Option<(String, i64)> = tx
        .query_row(
            "SELECT t.embed_hash, f.excluded
             FROM topics t
             JOIN files f ON f.id = t.file_id
             WHERE t.id = ?1",
            params![topic_pk],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let Some((current_hash, excluded)) = current else {
        return Ok(false);
    };
    if excluded != 0 || current_hash != embed_hash {
        return Ok(false);
    }

    let dim = vec.len() as i32;
    let blob = encode_f32_le(vec);
    tx.execute(
        "INSERT INTO embeddings(topic_pk, model_id, embed_hash, dim, vec)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(topic_pk, model_id) DO UPDATE SET
            embed_hash = excluded.embed_hash,
            dim = excluded.dim,
            vec = excluded.vec,
            created_at = datetime('now')",
        params![topic_pk, model_id, embed_hash, dim, blob],
    )?;
    tx.commit()?;
    Ok(true)
}

pub fn get_embedding(
    conn: &Connection,
    topic_pk: i64,
    model_id: &str,
) -> Result<Option<EmbeddingRecord>, AppError> {
    let row = conn
        .query_row(
            "SELECT topic_pk, model_id, embed_hash, dim, vec
             FROM embeddings WHERE topic_pk = ?1 AND model_id = ?2",
            params![topic_pk, model_id],
            |r| {
                let blob: Vec<u8> = r.get(4)?;
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, blob))
            },
        )
        .optional()?;

    match row {
        Some((topic_pk, model_id, embed_hash, dim, blob)) => Ok(Some(EmbeddingRecord {
            topic_pk,
            model_id,
            embed_hash,
            dim,
            vec: decode_f32_le(&blob)?,
        })),
        None => Ok(None),
    }
}

/// Pending rule from `design.md §2.3`:
/// Needs vector <=> no row for `(topic_pk, model_id)` OR `embeddings.embed_hash != topics.embed_hash`.
pub fn list_pending_topics(
    conn: &Connection,
    model_id: &str,
    limit: usize,
) -> Result<Vec<(i64, String)>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.embed_hash
         FROM topics t
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         LEFT JOIN embeddings e ON e.topic_pk = t.id AND e.model_id = ?1
         WHERE d.enabled = 1
           AND f.excluded = 0
           AND f.status != 'failed'
           AND (e.topic_pk IS NULL OR e.embed_hash != t.embed_hash)
         ORDER BY t.id ASC
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![model_id, limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn count_vector_coverage(
    conn: &Connection,
    model_id: Option<&str>,
) -> Result<(u64, u64), AppError> {
    let eligible: i64 = conn.query_row(
        "SELECT COUNT(*)
         FROM topics t
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'",
        [],
        |r| r.get(0),
    )?;

    let ready: i64 = if let Some(mid) = model_id {
        conn.query_row(
            "SELECT COUNT(*)
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             JOIN embeddings e ON e.topic_pk = t.id AND e.model_id = ?1
             WHERE d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'
               AND e.embed_hash = t.embed_hash",
            params![mid],
            |r| r.get(0),
        )?
    } else {
        0
    };

    Ok((ready.max(0) as u64, eligible.max(0) as u64))
}

pub fn delete_inactive_model_embeddings(
    conn: &Connection,
    active_model_id: &str,
) -> Result<usize, AppError> {
    let deleted = conn.execute(
        "DELETE FROM embeddings WHERE model_id != ?1",
        params![active_model_id],
    )?;
    Ok(deleted)
}
