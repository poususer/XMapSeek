use std::cmp::Ordering;
use std::collections::BinaryHeap;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

use crate::dto::{Id, MatchBy, PathFilter};
use crate::error::{AppError, ErrorCode};
use crate::search::retriever::{CancelToken, RankedNode, ScopedQuery};
use crate::semantic::l2_normalize_in_place;
use crate::storage::embeddings::{decode_f32_le, encode_f32_le};
use crate::storage::Storage;

pub const DEFAULT_VECTOR_TOP_K: usize = 200;
pub const VECTOR_SCAN_CHUNK_SIZE: usize = 1024;
pub const PRECISE_ADVISORY_MAX_TOPICS: u64 = 30_000;
const SNIPPET_MAX_CHARS: usize = 160;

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
    let labels: Vec<String> = serde_json::from_str(labels_json).unwrap_or_default();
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
    let mut stmt = conn.prepare(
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
        let topic_pk: i64 = r.get(0)?;
        let embed_hash: String = r.get(1)?;
        let file_stem: String = r.get(2)?;
        let breadcrumb: String = r.get(3)?;
        let sheet_title: String = r.get(4)?;
        let title: String = r.get(5)?;
        let notes_plain: String = r.get(6)?;
        let labels_json: String = r.get(7)?;
        Ok((
            topic_pk,
            embed_hash,
            file_stem,
            breadcrumb,
            sheet_title,
            title,
            notes_plain,
            labels_json,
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
/// Returns `(committed_count, rejected_stale_count)`.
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

struct ScopeSql {
    where_clause: String,
    params: Vec<SqlValue>,
}

fn build_scope_sql(path_filters: Option<&[PathFilter]>, file_id: Option<Id>) -> ScopeSql {
    let mut clauses = vec![
        "d.enabled = 1".to_string(),
        "f.excluded = 0".to_string(),
        "f.status != 'failed'".to_string(),
    ];
    let mut params: Vec<SqlValue> = Vec::new();

    if let Some(fid) = file_id {
        clauses.push("f.id = ?".to_string());
        params.push(SqlValue::Integer(fid));
    }

    if let Some(filters) = path_filters {
        if !filters.is_empty() {
            let mut or_parts = Vec::with_capacity(filters.len());
            for pf in filters {
                if let Some(ref subdir) = pf.subdir {
                    or_parts.push("(f.dir_id = ? AND f.subdir = ?)".to_string());
                    params.push(SqlValue::Integer(pf.dir_id));
                    params.push(SqlValue::Text(subdir.to_lowercase()));
                } else {
                    or_parts.push("f.dir_id = ?".to_string());
                    params.push(SqlValue::Integer(pf.dir_id));
                }
            }
            clauses.push(format!("({})", or_parts.join(" OR ")));
        }
    }

    ScopeSql {
        where_clause: clauses.join(" AND "),
        params,
    }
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
    let eligible: i64 =
        conn.query_row(&eligible_sql, params_from_iter(scope.params.clone()), |r| {
            r.get(0)
        })?;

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
        conn.query_row(&ready_sql, params_from_iter(bound), |r| r.get::<_, i64>(0))?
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
    a.iter()
        .zip(b.iter())
        .map(|(&x, &y)| (x as f64) * (y as f64))
        .sum()
}

/// Streaming chunked exact inner-product scan over `embeddings` for `model_id`,
/// keeping only Top-K in memory (never loading the full vector table into RAM).
pub fn search_vectors_top_k(
    conn: &Connection,
    model_id: &str,
    query_vec: &[f32],
    scoped: &ScopedQuery<'_>,
    top_k: usize,
) -> Result<Vec<RankedNode>, AppError> {
    search_vectors_top_k_chunked(
        conn,
        model_id,
        query_vec,
        scoped,
        top_k,
        VECTOR_SCAN_CHUNK_SIZE,
    )
}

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
    let expected_dim = query_vec.len();
    let scope = build_scope_sql(scoped.path_filters, scoped.file_id);

    let chunk_sql = format!(
        "SELECT t.id, e.dim, e.vec
         FROM embeddings e
         JOIN topics t ON t.id = e.topic_pk
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE e.model_id = ?
           AND e.embed_hash = t.embed_hash
           AND {}
           AND t.id > ?
         ORDER BY t.id ASC
         LIMIT ?",
        scope.where_clause
    );

    let mut stmt = conn.prepare(&chunk_sql)?;
    let mut heap: BinaryHeap<HeapEntry> = BinaryHeap::with_capacity(top_k + 1);
    let mut last_pk: i64 = 0;

    loop {
        if scoped.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }

        let mut bound = Vec::with_capacity(3 + scope.params.len());
        bound.push(SqlValue::Text(model_id.to_string()));
        bound.extend(scope.params.iter().cloned());
        bound.push(SqlValue::Integer(last_pk));
        bound.push(SqlValue::Integer(chunk_limit as i64));

        let mut rows_in_chunk = 0usize;
        let rows = stmt.query_map(params_from_iter(bound), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i32>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        })?;

        for row in rows {
            let (topic_pk, dim, blob) = row?;
            last_pk = topic_pk;
            rows_in_chunk += 1;

            if dim as usize != expected_dim {
                continue;
            }
            let Ok(vec) = decode_f32_le(&blob) else {
                continue;
            };
            if vec.len() != expected_dim {
                continue;
            }
            let score = dot_product(query_vec, &vec);
            if !score.is_finite() {
                continue;
            }

            let entry = HeapEntry { score, topic_pk };
            if heap.len() < top_k {
                heap.push(entry);
            } else if let Some(&worst) = heap.peek() {
                // Keep entry if strictly better than current worst in min-heap.
                if entry < worst {
                    heap.pop();
                    heap.push(entry);
                }
            }
        }

        if rows_in_chunk < chunk_limit {
            break;
        }
    }

    if heap.is_empty() {
        return Ok(Vec::new());
    }

    let mut winners: Vec<HeapEntry> = heap.into_vec();
    winners.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.topic_pk.cmp(&b.topic_pk))
    });

    hydrate_ranked_nodes(conn, &winners, &scoped.cancel)
}

fn hydrate_ranked_nodes(
    conn: &Connection,
    winners: &[HeapEntry],
    cancel: &CancelToken,
) -> Result<Vec<RankedNode>, AppError> {
    use std::collections::HashMap;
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
    let mut stmt = conn.prepare(&sql)?;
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
            let snippet = build_snippet(&notes_plain);
            let labels: Vec<String> = serde_json::from_str(&labels_json).unwrap_or_default();
            let breadcrumb_vec: Vec<String> = if breadcrumb.is_empty() {
                Vec::new()
            } else {
                breadcrumb.split('\x1F').map(str::to_string).collect()
            };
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
                snippet,
                labels,
                sheet_title,
                breadcrumb: breadcrumb_vec,
                depth: depth.max(0) as u32,
                matched_by: vec![MatchBy::Semantic],
                score: w.score,
                rank: (idx + 1) as u32,
            });
        }
    }
    Ok(out)
}

fn build_snippet(notes_plain: &str) -> String {
    if notes_plain.is_empty() {
        return String::new();
    }
    let mut chars = notes_plain.chars();
    let truncated: String = chars.by_ref().take(SNIPPET_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}
