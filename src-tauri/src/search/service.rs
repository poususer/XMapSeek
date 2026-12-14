use std::collections::HashMap;
use std::time::Instant;

use rusqlite::Connection;

use crate::dto::{
    CoverageMode, DegradedReason, FileGroup, Hit, Id, SearchCoverage, SearchDegraded, SearchMode,
    SearchRequest, SearchResponse,
};
use crate::error::{AppError, ErrorCode};
use crate::search::lexical::query::{count_eligible_in_scope, LexicalRetriever};
use crate::search::retriever::{CancelToken, RankedNode, ScopedQuery, SearchCancellation};
use crate::storage::Storage;

pub const MAX_CANDIDATES: usize = 500;
pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 200;
pub const MAX_QUERY_CHARS: usize = 256;

/// Unified search entry point (`design.md §1.3 & §3.2`).
pub fn search(
    storage: &Storage,
    req: &SearchRequest,
    cancellation: Option<&SearchCancellation>,
) -> Result<SearchResponse, AppError> {
    let cancel = match (&req.request_id, cancellation) {
        (Some(_), Some(tracker)) => tracker.next_token(),
        _ => SearchCancellation::noop_token(),
    };
    search_with_cancel(storage, req, cancel, false)
}

pub fn search_with_cancel(
    storage: &Storage,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
) -> Result<SearchResponse, AppError> {
    validate_request(req)?;
    storage.read(|conn| search_on_conn(conn, req, cancel.clone(), force_sequential_fallback))
}

pub fn search_on_conn(
    conn: &Connection,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
) -> Result<SearchResponse, AppError> {
    let started = Instant::now();
    validate_request(req)?;

    if cancel.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    let offset = req.offset.unwrap_or(0) as usize;

    let scoped = ScopedQuery {
        query: req.query.trim(),
        path_filters: req.path_filters.as_deref(),
        file_id: req.file_id,
        cancel,
        force_sequential_fallback,
    };

    let retriever = LexicalRetriever::new(conn);
    let output = retriever.retrieve_detailed(&scoped)?;

    let total_untruncated = output.nodes.len();
    let truncated = total_untruncated > MAX_CANDIDATES;
    let capped_total = total_untruncated.min(MAX_CANDIDATES);

    let paged_hits: Vec<Hit> = output
        .nodes
        .into_iter()
        .take(MAX_CANDIDATES)
        .skip(offset)
        .take(limit)
        .map(node_to_hit)
        .collect();

    let groups = group_hits_by_file(&paged_hits);
    let eligible = count_eligible_in_scope(conn, req.path_filters.as_deref(), req.file_id)?;

    let degraded = if output.degraded_fallback {
        Some(SearchDegraded {
            reason: DegradedReason::Building,
        })
    } else if req.mode != SearchMode::Lexical {
        Some(SearchDegraded {
            reason: DegradedReason::SemanticOff,
        })
    } else {
        None
    };

    Ok(SearchResponse {
        total: capped_total as u64,
        truncated,
        hits: paged_hits,
        groups,
        coverage: SearchCoverage {
            mode: CoverageMode::Lexical,
            vector_ready: 0,
            eligible,
        },
        degraded,
        took_ms: started.elapsed().as_millis() as u64,
    })
}

pub fn validate_request(req: &SearchRequest) -> Result<(), AppError> {
    let trimmed = req.query.trim();
    let len = trimmed.chars().count();
    if len == 0 || len > MAX_QUERY_CHARS {
        return Err(AppError::invalid_argument(
            "query",
            "Query length must be 1..256 characters",
        ));
    }
    Ok(())
}

fn node_to_hit(node: RankedNode) -> Hit {
    Hit {
        file_id: node.file_id,
        dir_id: node.dir_id,
        file_name: node.file_name,
        rel_path: node.rel_path,
        file_stale: node.file_stale,
        topic_id: node.topic_id,
        title: node.title,
        title_ranges: node.title_ranges,
        snippet: node.snippet,
        labels: node.labels,
        sheet_title: node.sheet_title,
        breadcrumb: node.breadcrumb,
        depth: node.depth,
        matched_by: node.matched_by,
        score: node.score,
        rank: node.rank,
    }
}

fn group_hits_by_file(hits: &[Hit]) -> Vec<FileGroup> {
    let mut by_file: HashMap<Id, FileGroup> = HashMap::new();
    for hit in hits {
        by_file
            .entry(hit.file_id)
            .and_modify(|group| {
                group.count += 1;
                if hit.rank < group.best_rank {
                    group.best_rank = hit.rank;
                }
                group.hits.push(hit.clone());
            })
            .or_insert_with(|| FileGroup {
                file_id: hit.file_id,
                file_name: hit.file_name.clone(),
                rel_path: hit.rel_path.clone(),
                count: 1,
                best_rank: hit.rank,
                hits: vec![hit.clone()],
            });
    }
    let mut groups: Vec<FileGroup> = by_file.into_values().collect();
    groups.sort_by_key(|g| g.best_rank);
    groups
}
