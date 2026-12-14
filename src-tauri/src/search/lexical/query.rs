use std::collections::HashSet;

use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection};

use crate::dto::{Id, MatchBy, PathFilter};
use crate::error::{AppError, ErrorCode};
use crate::search::lexical::encode::{
    build_fts_match_expr, encode_query_terms, CHANNEL_LABELS, CHANNEL_NOTES, CHANNEL_PINYIN_FULL,
    CHANNEL_PINYIN_INIT, CHANNEL_TITLE, LABEL_SEPARATOR,
};
use crate::search::lexical::fold::{find_utf16_ranges, first_char_offset, fold_text};
use crate::search::lexical::pinyin::{find_pinyin_utf16_ranges, title_to_pinyin};
use crate::search::retriever::{RankedNode, Retriever, ScopedQuery};

pub const CHANNEL_CANDIDATE_LIMIT: usize = 2000;
const FETCH_CHUNK_SIZE: usize = 400;
const SNIPPET_MAX_CHARS: usize = 160;

#[derive(Debug, Clone)]
pub struct LexicalRetrievalOutput {
    pub nodes: Vec<RankedNode>,
    pub degraded_fallback: bool,
    pub candidate_count: usize,
}

pub struct LexicalRetriever<'a> {
    conn: &'a Connection,
}

impl<'a> LexicalRetriever<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn retrieve_detailed(
        &self,
        q: &ScopedQuery<'_>,
    ) -> Result<LexicalRetrievalOutput, AppError> {
        execute_lexical_query(self.conn, q)
    }
}

impl<'a> Retriever for LexicalRetriever<'a> {
    fn retrieve(&self, q: &ScopedQuery<'_>) -> Result<Vec<RankedNode>, AppError> {
        Ok(self.retrieve_detailed(q)?.nodes)
    }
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

struct CandidateRow {
    topic_pk: i64,
    file_id: Id,
    dir_id: Id,
    file_name: String,
    rel_path: String,
    file_status: String,
    topic_id: String,
    title: String,
    notes_plain: String,
    labels_json: String,
    sheet_title: String,
    breadcrumb: String,
    depth: i32,
    title_fold: String,
    notes_fold: String,
    labels_fold: String,
    pinyin_full: String,
    pinyin_init: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum MatchTier {
    Exact = 0,
    Substring = 1,
    Label = 2,
    Notes = 3,
    FullPinyin = 4,
    Initials = 5,
}

impl MatchTier {
    fn base_score(self) -> f64 {
        match self {
            Self::Exact => 1000.0,
            Self::Substring => 800.0,
            Self::Label => 600.0,
            Self::Notes => 400.0,
            Self::FullPinyin => 200.0,
            Self::Initials => 100.0,
        }
    }
}

struct ScoredCandidate {
    tier: MatchTier,
    first_pos: usize,
    field_len: usize,
    node: RankedNode,
}

pub fn count_eligible_in_scope(
    conn: &Connection,
    path_filters: Option<&[PathFilter]>,
    file_id: Option<Id>,
) -> Result<u64, AppError> {
    let scope = build_scope_sql(path_filters, file_id);
    let sql = format!(
        "SELECT COUNT(*)
         FROM topics t
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         WHERE {}",
        scope.where_clause
    );
    let count: i64 = conn.query_row(&sql, params_from_iter(scope.params), |r| r.get(0))?;
    Ok(count.max(0) as u64)
}

pub fn execute_lexical_query(
    conn: &Connection,
    q: &ScopedQuery<'_>,
) -> Result<LexicalRetrievalOutput, AppError> {
    if q.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let trimmed = q.query.trim();
    let q_fold = fold_text(trimmed);
    if q_fold.is_empty() {
        return Err(AppError::invalid_argument(
            "query",
            "Query must not be empty",
        ));
    }

    let is_ascii_alnum = q_fold.chars().all(|c| c.is_ascii_alphanumeric());
    let scope = build_scope_sql(q.path_filters, q.file_id);

    let mut degraded_fallback = q.force_sequential_fallback;
    let mut candidate_pks: Vec<i64> = Vec::new();

    if !degraded_fallback {
        let mut channels = vec![CHANNEL_TITLE, CHANNEL_LABELS, CHANNEL_NOTES];
        if is_ascii_alnum {
            channels.push(CHANNEL_PINYIN_FULL);
            channels.push(CHANNEL_PINYIN_INIT);
        }

        let mut seen_pks = HashSet::new();
        let sql = format!(
            "SELECT fts.rowid
             FROM topics_fts fts
             JOIN topics t ON t.id = fts.rowid
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             WHERE topics_fts MATCH ? AND {}
             LIMIT ?",
            scope.where_clause
        );

        let mut fts_error = false;
        for prefix in channels {
            if q.is_cancelled() {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "Search request cancelled",
                ));
            }
            let terms = encode_query_terms(prefix, &q_fold);
            let Some(match_expr) = build_fts_match_expr(&terms) else {
                continue;
            };

            let mut bound: Vec<SqlValue> = Vec::with_capacity(2 + scope.params.len());
            bound.push(SqlValue::Text(match_expr));
            bound.extend(scope.params.iter().cloned());
            bound.push(SqlValue::Integer(CHANNEL_CANDIDATE_LIMIT as i64));

            match query_fts_channel(conn, &sql, bound) {
                Ok(pks) => {
                    for pk in pks {
                        if seen_pks.insert(pk) {
                            candidate_pks.push(pk);
                        }
                    }
                }
                Err(_) => {
                    fts_error = true;
                    break;
                }
            }
        }

        if fts_error || (candidate_pks.is_empty() && fts_index_missing_while_lex_exists(conn)?) {
            degraded_fallback = true;
            candidate_pks.clear();
        }
    }

    let candidate_rows = if degraded_fallback {
        fetch_all_scoped_rows_for_fallback(conn, &scope, &q.cancel)?
    } else {
        fetch_candidates_by_pks(conn, &candidate_pks, &q.cancel)?
    };

    let candidate_count = candidate_rows.len();
    let mut scored: Vec<ScoredCandidate> = Vec::new();

    for (idx, row) in candidate_rows.into_iter().enumerate() {
        if idx % 256 == 0 && q.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }
        if let Some(hit) = verify_and_score_row(row, &q_fold, is_ascii_alnum) {
            scored.push(hit);
        }
    }

    if q.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    scored.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| a.first_pos.cmp(&b.first_pos))
            .then_with(|| a.field_len.cmp(&b.field_len))
            .then_with(|| a.node.topic_pk.cmp(&b.node.topic_pk))
    });

    let nodes = scored
        .into_iter()
        .enumerate()
        .map(|(i, mut s)| {
            s.node.rank = (i + 1) as u32;
            s.node
        })
        .collect();

    Ok(LexicalRetrievalOutput {
        nodes,
        degraded_fallback,
        candidate_count,
    })
}

fn query_fts_channel(
    conn: &Connection,
    sql: &str,
    params: Vec<SqlValue>,
) -> Result<Vec<i64>, rusqlite::Error> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params_from_iter(params), |row| row.get(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn fts_index_missing_while_lex_exists(conn: &Connection) -> Result<bool, AppError> {
    let has_lex: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM topic_lex)", [], |r| r.get(0))
        .unwrap_or(false);
    if !has_lex {
        return Ok(false);
    }
    let has_fts: bool = conn
        .query_row("SELECT EXISTS(SELECT 1 FROM topics_fts)", [], |r| r.get(0))
        .unwrap_or(false);
    Ok(!has_fts)
}

fn map_candidate_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateRow> {
    Ok(CandidateRow {
        topic_pk: row.get(0)?,
        file_id: row.get(1)?,
        dir_id: row.get(2)?,
        file_name: row.get(3)?,
        rel_path: row.get(4)?,
        file_status: row.get(5)?,
        topic_id: row.get(6)?,
        title: row.get(7)?,
        notes_plain: row.get(8)?,
        labels_json: row.get(9)?,
        sheet_title: row.get(10)?,
        breadcrumb: row.get(11)?,
        depth: row.get(12)?,
        title_fold: row.get(13)?,
        notes_fold: row.get(14)?,
        labels_fold: row.get(15)?,
        pinyin_full: row.get(16)?,
        pinyin_init: row.get(17)?,
    })
}

fn fetch_candidates_by_pks(
    conn: &Connection,
    pks: &[i64],
    cancel: &crate::search::retriever::CancelToken,
) -> Result<Vec<CandidateRow>, AppError> {
    if pks.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(pks.len());
    for chunk in pks.chunks(FETCH_CHUNK_SIZE) {
        if cancel.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT t.id, t.file_id, f.dir_id, f.file_name, f.rel_path, f.status,
                    t.topic_id, t.title, t.notes_plain, t.labels_json, t.sheet_title,
                    t.breadcrumb, t.depth,
                    lx.title_fold, lx.notes_fold, lx.labels_fold, lx.pinyin_full, lx.pinyin_init
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN topic_lex lx ON lx.topic_pk = t.id
             WHERE t.id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params_from_iter(chunk.iter().copied().map(SqlValue::Integer)),
            map_candidate_row,
        )?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

fn fetch_all_scoped_rows_for_fallback(
    conn: &Connection,
    scope: &ScopeSql,
    cancel: &crate::search::retriever::CancelToken,
) -> Result<Vec<CandidateRow>, AppError> {
    if cancel.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }
    let sql = format!(
        "SELECT t.id, t.file_id, f.dir_id, f.file_name, f.rel_path, f.status,
                t.topic_id, t.title, t.notes_plain, t.labels_json, t.sheet_title,
                t.breadcrumb, t.depth,
                lx.title_fold, lx.notes_fold, lx.labels_fold, lx.pinyin_full, lx.pinyin_init
         FROM topics t
         JOIN files f ON f.id = t.file_id
         JOIN directories d ON d.id = f.dir_id
         JOIN topic_lex lx ON lx.topic_pk = t.id
         WHERE {}
         ORDER BY t.id ASC",
        scope.where_clause
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(scope.params.clone()), map_candidate_row)?;
    let mut out = Vec::new();
    for (idx, row) in rows.enumerate() {
        if idx % 256 == 0 && cancel.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }
        out.push(row?);
    }
    Ok(out)
}

fn verify_and_score_row(
    row: CandidateRow,
    q_fold: &str,
    is_ascii_alnum: bool,
) -> Option<ScoredCandidate> {
    let mut matched_by = Vec::new();
    let mut best_tier: Option<(MatchTier, usize, usize)> = None;

    let mut record_tier = |tier: MatchTier, first_pos: usize, field_len: usize| {
        if best_tier.is_none() {
            best_tier = Some((tier, first_pos, field_len));
        }
    };

    if row.title_fold == q_fold {
        matched_by.push(MatchBy::Exact);
        record_tier(MatchTier::Exact, 0, row.title_fold.chars().count());
    } else if let Some(pos) = first_char_offset(&row.title_fold, q_fold) {
        matched_by.push(MatchBy::Substring);
        record_tier(MatchTier::Substring, pos, row.title_fold.chars().count());
    }

    let label_match = row
        .labels_fold
        .split(LABEL_SEPARATOR)
        .filter(|s| !s.is_empty())
        .filter_map(|lbl| first_char_offset(lbl, q_fold).map(|pos| (pos, lbl.chars().count())))
        .min();
    if let Some((pos, len)) = label_match {
        matched_by.push(MatchBy::Label);
        record_tier(MatchTier::Label, pos, len);
    }

    if let Some(pos) = first_char_offset(&row.notes_fold, q_fold) {
        matched_by.push(MatchBy::Notes);
        record_tier(MatchTier::Notes, pos, row.notes_fold.chars().count());
    }

    if is_ascii_alnum {
        if let Some(pos) = first_char_offset(&row.pinyin_full, q_fold) {
            matched_by.push(MatchBy::FullPinyin);
            record_tier(MatchTier::FullPinyin, pos, row.pinyin_full.len());
        }
        if let Some(pos) = first_char_offset(&row.pinyin_init, q_fold) {
            matched_by.push(MatchBy::Initials);
            record_tier(MatchTier::Initials, pos, row.pinyin_init.len());
        }
    }

    let (tier, first_pos, field_len) = best_tier?;

    let title_ranges = if matched_by.contains(&MatchBy::Exact)
        || matched_by.contains(&MatchBy::Substring)
    {
        find_utf16_ranges(&row.title, q_fold)
    } else if is_ascii_alnum
        && (matched_by.contains(&MatchBy::FullPinyin) || matched_by.contains(&MatchBy::Initials))
    {
        let py = title_to_pinyin(&row.title);
        let full_ranges = if matched_by.contains(&MatchBy::FullPinyin) {
            find_pinyin_utf16_ranges(&py.full, &py.full_char_utf16_spans, q_fold)
        } else {
            Vec::new()
        };
        if !full_ranges.is_empty() {
            full_ranges
        } else {
            find_pinyin_utf16_ranges(&py.initials, &py.init_char_utf16_spans, q_fold)
        }
    } else {
        Vec::new()
    };

    let snippet = build_snippet(&row.notes_plain);
    let labels: Vec<String> = serde_json::from_str(&row.labels_json).unwrap_or_default();
    let breadcrumb: Vec<String> = if row.breadcrumb.is_empty() {
        Vec::new()
    } else {
        row.breadcrumb.split('\x1F').map(str::to_string).collect()
    };

    let score = (tier.base_score()
        - (first_pos as f64) * 0.01
        - (field_len as f64) * 0.0001
        - (row.topic_pk as f64) * 1e-9)
        .max(0.001);

    Some(ScoredCandidate {
        tier,
        first_pos,
        field_len,
        node: RankedNode {
            topic_pk: row.topic_pk,
            file_id: row.file_id,
            dir_id: row.dir_id,
            file_name: row.file_name,
            rel_path: row.rel_path,
            file_stale: row.file_status == "stale",
            topic_id: row.topic_id,
            title: row.title,
            title_ranges,
            snippet,
            labels,
            sheet_title: row.sheet_title,
            breadcrumb,
            depth: row.depth.max(0) as u32,
            matched_by,
            score,
            rank: 0,
        },
    })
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
