use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use crate::dto::{Id, MatchBy, PathFilter};
use crate::error::{AppError, ErrorCode};
use crate::search::retriever::{CancelToken, RankedNode, ScopedQuery};
use crate::search::scope::{build_scope_sql, build_snippet, parse_labels_json, split_breadcrumb};
use crate::semantic::l2_normalize_in_place;
use crate::storage::embeddings::encode_f32_le;
use crate::storage::Storage;

pub const DEFAULT_VECTOR_TOP_K: usize = 200;
pub const VECTOR_SCAN_CHUNK_SIZE: usize = 1024;
pub const PRECISE_ADVISORY_MAX_TOPICS: u64 = 30_000;

#[derive(Debug, Clone)]
pub struct PendingEmbedTopic {
    pub topic_pk: i64,
    pub embed_hash: String,
    pub embed_text: String,
}

#[derive(Debug, Clone)]
pub struct VectorWriteItem {
    pub topic_pk: i64,
    pub embed_hash: String,
    pub vec: Vec<f32>,
}

/// Reconstructs `embed_text_v1` directly from persisted `files` and `topics` columns
/// (`file_stem › sheet_title › ancestors › title` + notes + labels).
pub fn build_embed_text_from_row(
    file_stem: &str,
    breadcrumb: &str,
    sheet_title: &str,
    title: &str,
    notes_plain: &str,
    labels_json: &str,
) -> String {
    let mut path_segments: Vec<&str> = Vec::new();
    path_segments.push(file_stem);
    if breadcrumb.is_empty() {
        path_segments.push(sheet_title);
        path_segments.push(title);
    } else {
        path_segments.extend(breadcrumb.split('\x1F'));
    }

    let mut sections = vec![path_segments.join(" › ")];
    if !notes_plain.is_empty() {
        sections.push(notes_plain.to_string());
    }
    let labels = parse_labels_json(labels_json);
    if !labels.is_empty() {
        sections.push(labels.join(", "));
    }
    sections.join("\n")
}

/// Lists up to `limit` topics needing vectors for `model_id` (`design.md §2.3`).
pub fn fetch_pending_embed_topics(
    conn: &Connection,
    model_id: &str,
    limit: usize,
) -> Result<Vec<PendingEmbedTopic>, AppError> {
    let mut stmt = conn.prepare_cached(
        "SELECT t.id, t.embed_hash, f.file_stem, t.breadcrumb, t.sheet_title,
                t.title, t.notes_plain, t.labels_json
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
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;

    let mut out = Vec::new();
    for row in rows {
        let (
            topic_pk,
            embed_hash,
            file_stem,
            breadcrumb,
            sheet_title,
            title,
            notes_plain,
            labels_json,
        ) = row?;
        let embed_text = build_embed_text_from_row(
            &file_stem,
            &breadcrumb,
            &sheet_title,
            &title,
            &notes_plain,
            &labels_json,
        );
        out.push(PendingEmbedTopic {
            topic_pk,
            embed_hash,
            embed_text,
        });
    }
    Ok(out)
}

/// Persists a batch of vectors in one transaction, re-verifying inside the transaction
/// that `topics.embed_hash` still matches and the file is not excluded/disabled.
pub fn write_embeddings_batch_if_fresh(
    storage: &Storage,
    model_id: &str,
    items: &[VectorWriteItem],
) -> Result<(usize, usize), AppError> {
    if items.is_empty() {
        return Ok((0, 0));
    }
    storage.write(|conn| write_embeddings_batch_tx(conn, model_id, items))
}

pub fn write_embeddings_batch_tx(
    conn: &mut Connection,
    model_id: &str,
    items: &[VectorWriteItem],
) -> Result<(usize, usize), AppError> {
    let tx = conn.transaction()?;
    let mut committed = 0usize;
    let mut rejected = 0usize;

    {
        let mut check_stmt = tx.prepare_cached(
            "SELECT t.embed_hash, f.excluded, d.enabled
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             WHERE t.id = ?1",
        )?;
        let mut upsert_stmt = tx.prepare_cached(
            "INSERT INTO embeddings(topic_pk, model_id, embed_hash, dim, vec)
             VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(topic_pk, model_id) DO UPDATE SET
                embed_hash = excluded.embed_hash,
                dim = excluded.dim,
                vec = excluded.vec,
                created_at = datetime('now')",
        )?;

        for item in items {
            let current: Option<(String, i64, i64)> = check_stmt
                .query_row(params![item.topic_pk], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;

            let Some((cur_hash, excluded, enabled)) = current else {
                rejected += 1;
                continue;
            };
            if excluded != 0 || enabled == 0 || cur_hash != item.embed_hash {
                rejected += 1;
                continue;
            }

            let mut normalized = item.vec.clone();
            if l2_normalize_in_place(&mut normalized).is_err() {
                rejected += 1;
                continue;
            }
            let dim = normalized.len() as i32;
            let blob = encode_f32_le(&normalized);
            upsert_stmt.execute(params![item.topic_pk, model_id, item.embed_hash, dim, blob])?;
            committed += 1;
        }
    }

    tx.commit()?;
    Ok((committed, rejected))
}

/// Counts `(vector_ready, eligible)` within the query's `pathFilters`/`fileId` scope
/// where `embeddings.embed_hash == topics.embed_hash`.
pub fn count_scoped_vector_coverage(
    conn: &Connection,
    model_id: Option<&str>,
    path_filters: Option<&[PathFilter]>,
    file_id: Option<Id>,
) -> Result<(u64, u64), AppError> {
    let scope = build_scope_sql(path_filters, file_id);
    let eligible_sql = format!(
        "SELECT COUNT(*)
         FROM topics t
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE {}",
        scope.where_clause
    );
    let mut elig_stmt = conn.prepare_cached(&eligible_sql)?;
    let eligible: i64 =
        elig_stmt.query_row(params_from_iter(scope.params.clone()), |r| r.get(0))?;

    let ready = if let Some(mid) = model_id {
        let ready_sql = format!(
            "SELECT COUNT(*)
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             JOIN embeddings e ON e.topic_pk = t.id AND e.model_id = ?
             WHERE {} AND e.embed_hash = t.embed_hash",
            scope.where_clause
        );
        let mut bound = Vec::with_capacity(1 + scope.params.len());
        bound.push(SqlValue::Text(mid.to_string()));
        bound.extend(scope.params);
        let mut ready_stmt = conn.prepare_cached(&ready_sql)?;
        ready_stmt.query_row(params_from_iter(bound), |r| r.get::<_, i64>(0))?
    } else {
        0
    };

    Ok((ready.max(0) as u64, eligible.max(0) as u64))
}

#[derive(Debug, Clone, Copy)]
struct HeapEntry {
    score: f64,
    topic_pk: i64,
}

impl PartialEq for HeapEntry {
    fn eq(&self, other: &Self) -> bool {
        self.topic_pk == other.topic_pk && self.score.to_bits() == other.score.to_bits()
    }
}
impl Eq for HeapEntry {}

// Min-heap ordering: smallest score (and largest topic_pk on tie) sits at top so it gets evicted first.
impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.topic_pk.cmp(&other.topic_pk))
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn dot_product(a: &[f32], b: &[f32]) -> f64 {
    let mut a0 = 0.0f64;
    let mut a1 = 0.0f64;
    let mut a2 = 0.0f64;
    let mut a3 = 0.0f64;
    let (ac, ar) = a.as_chunks::<4>();
    let (bc, br) = b.as_chunks::<4>();
    for (x, y) in ac.iter().zip(bc.iter()) {
        a0 += (x[0] as f64) * (y[0] as f64);
        a1 += (x[1] as f64) * (y[1] as f64);
        a2 += (x[2] as f64) * (y[2] as f64);
        a3 += (x[3] as f64) * (y[3] as f64);
    }
    let mut sum = (a0 + a1) + (a2 + a3);
    for (&x, &y) in ar.iter().zip(br.iter()) {
        sum += (x as f64) * (y as f64);
    }
    sum
}

/// Zero-copy, 4-way unrolled inner product directly over a raw little-endian f32 SQLite BLOB.
#[inline]
fn dot_product_le_bytes(query: &[f32], blob: &[u8]) -> Option<f64> {
    if blob.len() != query.len().saturating_mul(4) {
        return None;
    }
    let mut a0 = 0.0f64;
    let mut a1 = 0.0f64;
    let mut a2 = 0.0f64;
    let mut a3 = 0.0f64;
    let (qc, qr) = query.as_chunks::<4>();
    let (bc, br) = blob.as_chunks::<16>();
    for (q, b) in qc.iter().zip(bc.iter()) {
        let v0 = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let v1 = f32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        let v2 = f32::from_le_bytes([b[8], b[9], b[10], b[11]]);
        let v3 = f32::from_le_bytes([b[12], b[13], b[14], b[15]]);
        a0 += (q[0] as f64) * (v0 as f64);
        a1 += (q[1] as f64) * (v1 as f64);
        a2 += (q[2] as f64) * (v2 as f64);
        a3 += (q[3] as f64) * (v3 as f64);
    }
    let mut sum = (a0 + a1) + (a2 + a3);
    let (br4, _) = br.as_chunks::<4>();
    for (&q, b) in qr.iter().zip(br4.iter()) {
        let v = f32::from_le_bytes(*b);
        sum += (q as f64) * (v as f64);
    }
    Some(sum)
}

#[inline]
fn push_top_k(heap: &mut BinaryHeap<HeapEntry>, top_k: usize, score: f64, topic_pk: i64) {
    if !score.is_finite() {
        return;
    }
    let entry = HeapEntry { score, topic_pk };
    if heap.len() < top_k {
        heap.push(entry);
    } else if let Some(&worst) = heap.peek() {
        if entry < worst {
            heap.pop();
            heap.push(entry);
        }
    }
}

/// Single-pass zero-copy streaming exact inner-product scan over `embeddings` for `model_id`,
/// keeping only Top-K in memory with zero temp B-tree sorting and zero per-row heap allocations.
pub fn search_vectors_top_k(
    conn: &Connection,
    model_id: &str,
    query_vec: &[f32],
    scoped: &ScopedQuery<'_>,
    top_k: usize,
) -> Result<Vec<RankedNode>, AppError> {
    if top_k == 0 || query_vec.is_empty() {
        return Ok(Vec::new());
    }
    if scoped.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let expected_dim = query_vec.len() as i32;
    let scope = build_scope_sql(scoped.path_filters, scoped.file_id);
    // Single streaming cursor with NO ORDER BY -> zero SQLite temp B-tree sort!
    let sql = format!(
        "SELECT e.topic_pk, e.dim, e.vec
         FROM embeddings e
         JOIN topics t ON t.id = e.topic_pk
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE e.model_id = ?
           AND e.dim = ?
           AND e.embed_hash = t.embed_hash
           AND {}",
        scope.where_clause
    );

    let mut bound = Vec::with_capacity(2 + scope.params.len());
    bound.push(SqlValue::Text(model_id.to_string()));
    bound.push(SqlValue::Integer(expected_dim as i64));
    bound.extend(scope.params);

    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(bound))?;
    let mut heap: BinaryHeap<HeapEntry> = BinaryHeap::with_capacity(top_k + 1);
    let mut scanned = 0usize;

    while let Some(row) = rows.next()? {
        if (scanned & 0xFF) == 0 && scoped.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }
        scanned += 1;

        let topic_pk: i64 = row.get(0)?;
        let blob = row.get_ref(2)?.as_blob().unwrap_or(&[]);
        if let Some(score) = dot_product_le_bytes(query_vec, blob) {
            push_top_k(&mut heap, top_k, score, topic_pk);
        }
    }

    finalize_vector_winners(conn, heap, &scoped.cancel)
}

/// Chunked exact inner-product scan over `embeddings` using PK index order (`e.topic_pk > ?`)
/// and zero-copy blob scoring.
pub fn search_vectors_top_k_chunked(
    conn: &Connection,
    model_id: &str,
    query_vec: &[f32],
    scoped: &ScopedQuery<'_>,
    top_k: usize,
    chunk_size: usize,
) -> Result<Vec<RankedNode>, AppError> {
    if top_k == 0 || query_vec.is_empty() {
        return Ok(Vec::new());
    }
    let chunk_limit = chunk_size.max(1);
    let expected_dim = query_vec.len() as i32;
    let scope = build_scope_sql(scoped.path_filters, scoped.file_id);

    // Order by `e.topic_pk` with `+e.model_id` predicate avoids temp-B-tree sort on `idx_embeddings_model`.
    let chunk_sql = format!(
        "SELECT e.topic_pk, e.dim, e.vec
         FROM embeddings e
         JOIN topics t ON t.id = e.topic_pk
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE e.topic_pk > ?
           AND +e.model_id = ?
           AND e.dim = ?
           AND e.embed_hash = t.embed_hash
           AND {}
         ORDER BY e.topic_pk ASC
         LIMIT ?",
        scope.where_clause
    );

    let mut stmt = conn.prepare_cached(&chunk_sql)?;
    let mut heap: BinaryHeap<HeapEntry> = BinaryHeap::with_capacity(top_k + 1);
    let mut last_pk: i64 = 0;

    loop {
        if scoped.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }

        let mut bound = Vec::with_capacity(4 + scope.params.len());
        bound.push(SqlValue::Integer(last_pk));
        bound.push(SqlValue::Text(model_id.to_string()));
        bound.push(SqlValue::Integer(expected_dim as i64));
        bound.extend(scope.params.iter().cloned());
        bound.push(SqlValue::Integer(chunk_limit as i64));

        let mut rows_in_chunk = 0usize;
        let mut rows = stmt.query(params_from_iter(bound))?;

        while let Some(row) = rows.next()? {
            let topic_pk: i64 = row.get(0)?;
            last_pk = topic_pk;
            rows_in_chunk += 1;

            let blob = row.get_ref(2)?.as_blob().unwrap_or(&[]);
            if let Some(score) = dot_product_le_bytes(query_vec, blob) {
                push_top_k(&mut heap, top_k, score, topic_pk);
            }
        }

        if rows_in_chunk < chunk_limit {
            break;
        }
    }

    finalize_vector_winners(conn, heap, &scoped.cancel)
}

fn finalize_vector_winners(
    conn: &Connection,
    heap: BinaryHeap<HeapEntry>,
    cancel: &CancelToken,
) -> Result<Vec<RankedNode>, AppError> {
    if heap.is_empty() {
        return Ok(Vec::new());
    }
    let mut winners: Vec<HeapEntry> = heap.into_vec();
    winners.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.topic_pk.cmp(&b.topic_pk))
    });
    hydrate_ranked_nodes(conn, &winners, cancel)
}

fn hydrate_ranked_nodes(
    conn: &Connection,
    winners: &[HeapEntry],
    cancel: &CancelToken,
) -> Result<Vec<RankedNode>, AppError> {
    if winners.is_empty() {
        return Ok(Vec::new());
    }
    if cancel.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let placeholders = std::iter::repeat_n("?", winners.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT t.id, t.file_id, f.dir_id, f.file_name, f.rel_path, f.status,
                t.topic_id, t.title, t.notes_plain, t.labels_json, t.sheet_title,
                t.breadcrumb, t.depth
         FROM topics t
         JOIN files f ON f.id = t.file_id
         WHERE t.id IN ({placeholders})"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params_from_iter(winners.iter().map(|w| SqlValue::Integer(w.topic_pk))),
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Id>(1)?,
                r.get::<_, Id>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, i32>(12)?,
            ))
        },
    )?;

    let mut by_pk = HashMap::with_capacity(winners.len());
    for row in rows {
        let r = row?;
        by_pk.insert(r.0, r);
    }

    let mut out = Vec::with_capacity(winners.len());
    for (idx, w) in winners.iter().enumerate() {
        if let Some((
            _,
            file_id,
            dir_id,
            file_name,
            rel_path,
            file_status,
            topic_id,
            title,
            notes_plain,
            labels_json,
            sheet_title,
            breadcrumb,
            depth,
        )) = by_pk.remove(&w.topic_pk)
        {
            out.push(RankedNode {
                topic_pk: w.topic_pk,
                file_id,
                dir_id,
                file_name,
                rel_path,
                file_stale: file_status == "stale",
                topic_id,
                title,
                title_ranges: Vec::new(),
                snippet: build_snippet(&notes_plain),
                labels: parse_labels_json(&labels_json),
                sheet_title,
                breadcrumb: split_breadcrumb(&breadcrumb),
                depth: depth.max(0) as u32,
                matched_by: vec![MatchBy::Semantic],
                score: w.score,
                rank: (idx + 1) as u32,
            });
        }
    }
    Ok(out)
}
