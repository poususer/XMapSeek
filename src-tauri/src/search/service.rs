use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::dto::{
    CoverageMode, DegradedReason, FileGroup, Hit, Id, ModelPackageState, SearchCoverage,
    SearchDegraded, SearchMode, SearchRequest, SearchResponse, SemanticProvider,
};
use crate::error::{AppError, ErrorCode};
use crate::search::fusion::{fuse_rrf, RRF_CHANNEL_TOP_N};
use crate::search::lexical::query::{count_eligible_in_scope, LexicalRetriever};
use crate::search::retriever::{CancelToken, RankedNode, ScopedQuery, SearchCancellation};
use crate::semantic::manager::SemanticManager;
use crate::semantic::vector::{
    count_scoped_vector_coverage, search_vectors_top_k, DEFAULT_VECTOR_TOP_K,
};
use crate::semantic::worker::QueryActivityGate;
use crate::semantic::{Embedder, Purpose};
use crate::storage::Storage;

pub const MAX_CANDIDATES: usize = 500;
pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 200;
pub const MAX_QUERY_CHARS: usize = 256;
pub const DEFAULT_SEMANTIC_BUDGET: Duration = Duration::from_millis(800);

#[derive(Clone)]
pub struct SemanticSearchContext {
    pub embedder: Option<Arc<dyn Embedder>>,
    pub unavailable_reason: Option<DegradedReason>,
    pub query_gate: Option<QueryActivityGate>,
    pub budget: Duration,
}

impl Default for SemanticSearchContext {
    fn default() -> Self {
        Self {
            embedder: None,
            unavailable_reason: Some(DegradedReason::SemanticOff),
            query_gate: None,
            budget: DEFAULT_SEMANTIC_BUDGET,
        }
    }
}

/// Unified search entry point (`design.md §1.3 & §3.2`).
pub fn search(
    storage: &Storage,
    req: &SearchRequest,
    cancellation: Option<&SearchCancellation>,
) -> Result<SearchResponse, AppError> {
    search_with_semantic(storage, req, cancellation, None)
}

pub fn search_with_semantic(
    storage: &Storage,
    req: &SearchRequest,
    cancellation: Option<&SearchCancellation>,
    semantic: Option<&SemanticManager>,
) -> Result<SearchResponse, AppError> {
    let cancel = match (&req.request_id, cancellation) {
        (Some(_), Some(tracker)) => tracker.next_token(),
        _ => SearchCancellation::noop_token(),
    };
    let sem_ctx = semantic.map(context_from_manager);
    search_with_options(storage, req, cancel, false, sem_ctx.as_ref())
}

fn context_from_manager(mgr: &SemanticManager) -> SemanticSearchContext {
    let snap = mgr.runtime_snapshot();
    let unavailable_reason = match snap.config.provider {
        SemanticProvider::Off => Some(DegradedReason::SemanticOff),
        SemanticProvider::Onnx if snap.embedder.is_none() => {
            let tier = snap.config.onnx_tier.unwrap_or(crate::dto::ModelTier::Fast);
            let pkg_installed = mgr
                .manifest()
                .model_for_tier(tier)
                .ok()
                .map(|m| crate::semantic::manifest::inspect_package_status(mgr.models_root(), m))
                .is_some_and(|p| p.state == ModelPackageState::Installed);
            if pkg_installed {
                Some(DegradedReason::ProviderError)
            } else {
                Some(DegradedReason::ModelMissing)
            }
        }
        _ if snap.embedder.is_none() => Some(DegradedReason::ProviderError),
        _ => None,
    };

    SemanticSearchContext {
        embedder: snap.embedder,
        unavailable_reason,
        query_gate: Some(mgr.query_gate().clone()),
        budget: DEFAULT_SEMANTIC_BUDGET,
    }
}

pub fn search_with_cancel(
    storage: &Storage,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
) -> Result<SearchResponse, AppError> {
    search_with_options(storage, req, cancel, force_sequential_fallback, None)
}

pub fn search_with_options(
    storage: &Storage,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
    semantic: Option<&SemanticSearchContext>,
) -> Result<SearchResponse, AppError> {
    let started = Instant::now();
    validate_request(req)?;

    if cancel.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let _query_guard = semantic
        .and_then(|s| s.query_gate.as_ref())
        .map(QueryActivityGate::enter);

    if req.mode == SearchMode::Lexical {
        return run_lexical_only_storage(
            storage,
            req,
            cancel,
            force_sequential_fallback,
            None,
            started,
        );
    }

    let Some(sem_ctx) = semantic else {
        return run_lexical_only_storage(
            storage,
            req,
            cancel,
            force_sequential_fallback,
            Some(DegradedReason::SemanticOff),
            started,
        );
    };

    let Some(embedder) = sem_ctx.embedder.clone() else {
        let reason = sem_ctx
            .unavailable_reason
            .unwrap_or(DegradedReason::SemanticOff);
        return run_lexical_only_storage(
            storage,
            req,
            cancel,
            force_sequential_fallback,
            Some(reason),
            started,
        );
    };

    let model_id = embedder.model().model_id.clone();
    let query_text = req.query.trim().to_string();
    let path_filters_owned = req.path_filters.clone();
    let file_id = req.file_id;
    let storage_sem = storage.clone();
    let cancel_sem = cancel.clone();

    let (tx, rx) = mpsc::sync_channel::<Result<Vec<RankedNode>, AppError>>(1);
    std::thread::spawn(move || {
        let res = (|| -> Result<Vec<RankedNode>, AppError> {
            if cancel_sem.is_cancelled() {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "Search request cancelled",
                ));
            }
            let vecs = embedder.embed(Purpose::Query, &[query_text])?;
            let Some(query_vec) = vecs.into_iter().next() else {
                return Err(AppError::new(
                    ErrorCode::ProviderError,
                    "Embedder returned empty vector list",
                ));
            };
            if cancel_sem.is_cancelled() {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "Search request cancelled",
                ));
            }
            storage_sem.read(|conn| {
                let scoped = ScopedQuery {
                    query: "",
                    path_filters: path_filters_owned.as_deref(),
                    file_id,
                    cancel: cancel_sem.clone(),
                    force_sequential_fallback: false,
                };
                search_vectors_top_k(conn, &model_id, &query_vec, &scoped, DEFAULT_VECTOR_TOP_K)
            })
        })();
        let _ = tx.send(res);
    });

    // Run lexical retrieval on the caller thread in parallel with query embedding + vector scan.
    let (lex_nodes, lex_degraded_fallback) = storage.read(|conn| {
        let scoped = ScopedQuery {
            query: req.query.trim(),
            path_filters: req.path_filters.as_deref(),
            file_id: req.file_id,
            cancel: cancel.clone(),
            force_sequential_fallback,
        };
        if !force_sequential_fallback {
            if let Some(idx) = storage.lexical_index(conn)? {
                let out = idx.search(conn, &scoped, MAX_CANDIDATES, 0, MAX_CANDIDATES)?;
                return Ok((out.nodes, out.degraded_fallback));
            }
        }
        let out = LexicalRetriever::new(conn).retrieve_detailed(&scoped)?;
        Ok((out.nodes, out.degraded_fallback))
    })?;

    if cancel.is_cancelled() {
        return Err(AppError::new(
            ErrorCode::Cancelled,
            "Search request cancelled",
        ));
    }

    let remaining_budget = sem_ctx.budget.saturating_sub(started.elapsed());
    let sem_outcome = rx.recv_timeout(remaining_budget);

    let (sem_nodes_opt, sem_degraded_reason): (Option<Vec<RankedNode>>, Option<DegradedReason>) =
        match sem_outcome {
            Ok(Ok(nodes)) => (Some(nodes), None),
            Ok(Err(err)) => {
                if err.code == ErrorCode::Cancelled && cancel.is_cancelled() {
                    return Err(err);
                }
                let reason = match err.code {
                    ErrorCode::Timeout => DegradedReason::Timeout,
                    ErrorCode::ModelInvalid => DegradedReason::ModelMissing,
                    _ => DegradedReason::ProviderError,
                };
                (None, Some(reason))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (None, Some(DegradedReason::Timeout)),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                (None, Some(DegradedReason::ProviderError))
            }
        };

    let (vector_ready, eligible) = storage.read(|conn| {
        if sem_nodes_opt.is_some() {
            count_scoped_vector_coverage(
                conn,
                Some(&embedder_model_id(sem_ctx)),
                req.path_filters.as_deref(),
                req.file_id,
            )
        } else {
            let elig = count_eligible_in_scope(conn, req.path_filters.as_deref(), req.file_id)?;
            Ok((0, elig))
        }
    })?;

    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    let offset = req.offset.unwrap_or(0) as usize;

    let (combined_nodes, coverage_mode, final_degraded) = match sem_nodes_opt {
        Some(sem_nodes) => {
            let nodes = match req.mode {
                SearchMode::Hybrid => fuse_rrf(lex_nodes, sem_nodes, RRF_CHANNEL_TOP_N),
                SearchMode::Semantic => {
                    if sem_nodes.is_empty() && vector_ready == 0 {
                        lex_nodes
                    } else {
                        sem_nodes
                    }
                }
                SearchMode::Lexical => lex_nodes,
            };

            let degraded = if eligible > 0 && vector_ready == 0 {
                Some(SearchDegraded {
                    reason: DegradedReason::Building,
                })
            } else if vector_ready < eligible {
                Some(SearchDegraded {
                    reason: DegradedReason::PartialCoverage,
                })
            } else if lex_degraded_fallback {
                Some(SearchDegraded {
                    reason: DegradedReason::Building,
                })
            } else {
                None
            };

            (nodes, CoverageMode::Hybrid, degraded)
        }
        None => {
            let reason = sem_degraded_reason.unwrap_or(DegradedReason::ProviderError);
            (
                lex_nodes,
                CoverageMode::Lexical,
                Some(SearchDegraded { reason }),
            )
        }
    };

    Ok(finalize_response(
        combined_nodes,
        offset,
        limit,
        SearchCoverage {
            mode: coverage_mode,
            vector_ready,
            eligible,
        },
        final_degraded,
        started,
    ))
}

fn run_lexical_only_storage(
    storage: &Storage,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
    override_degraded: Option<DegradedReason>,
    started: Instant,
) -> Result<SearchResponse, AppError> {
    let limit = req.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
    let offset = req.offset.unwrap_or(0) as usize;

    storage.read(|conn| {
        if !force_sequential_fallback {
            if let Some(idx) = storage.lexical_index(conn)? {
                let scoped = ScopedQuery {
                    query: req.query.trim(),
                    path_filters: req.path_filters.as_deref(),
                    file_id: req.file_id,
                    cancel,
                    force_sequential_fallback: false,
                };
                let out = idx.search(conn, &scoped, MAX_CANDIDATES, offset, limit)?;
                let degraded = if out.degraded_fallback {
                    Some(SearchDegraded {
                        reason: DegradedReason::Building,
                    })
                } else {
                    override_degraded.map(|reason| SearchDegraded { reason })
                };
                let truncated = out.total_untruncated > MAX_CANDIDATES;
                let capped_total = out.total_untruncated.min(MAX_CANDIDATES);
                let paged_hits: Vec<Hit> = out.nodes.into_iter().map(node_to_hit).collect();
                let groups = group_hits_by_file(&paged_hits);

                return Ok(SearchResponse {
                    total: capped_total as u64,
                    truncated,
                    hits: paged_hits,
                    groups,
                    coverage: SearchCoverage {
                        mode: CoverageMode::Lexical,
                        vector_ready: 0,
                        eligible: out.eligible,
                    },
                    degraded,
                    took_ms: started.elapsed().as_millis() as u64,
                });
            }
        }
        run_lexical_only(
            conn,
            req,
            cancel,
            force_sequential_fallback,
            override_degraded,
            started,
        )
    })
}

fn embedder_model_id(ctx: &SemanticSearchContext) -> String {
    ctx.embedder
        .as_ref()
        .map(|e| e.model().model_id.clone())
        .unwrap_or_default()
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
    let fallback_degraded = if req.mode == SearchMode::Lexical {
        None
    } else {
        Some(DegradedReason::SemanticOff)
    };
    run_lexical_only(
        conn,
        req,
        cancel,
        force_sequential_fallback,
        fallback_degraded,
        started,
    )
}

fn run_lexical_only(
    conn: &Connection,
    req: &SearchRequest,
    cancel: CancelToken,
    force_sequential_fallback: bool,
    override_degraded: Option<DegradedReason>,
    started: Instant,
) -> Result<SearchResponse, AppError> {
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
    let eligible = count_eligible_in_scope(conn, req.path_filters.as_deref(), req.file_id)?;

    let degraded = if output.degraded_fallback {
        Some(SearchDegraded {
            reason: DegradedReason::Building,
        })
    } else {
        override_degraded.map(|reason| SearchDegraded { reason })
    };

    Ok(finalize_response(
        output.nodes,
        offset,
        limit,
        SearchCoverage {
            mode: CoverageMode::Lexical,
            vector_ready: 0,
            eligible,
        },
        degraded,
        started,
    ))
}

fn finalize_response(
    nodes: Vec<RankedNode>,
    offset: usize,
    limit: usize,
    coverage: SearchCoverage,
    degraded: Option<SearchDegraded>,
    started: Instant,
) -> SearchResponse {
    let total_untruncated = nodes.len();
    let truncated = total_untruncated > MAX_CANDIDATES;
    let capped_total = total_untruncated.min(MAX_CANDIDATES);

    let paged_hits: Vec<Hit> = nodes
        .into_iter()
        .take(MAX_CANDIDATES)
        .skip(offset)
        .take(limit)
        .map(node_to_hit)
        .collect();

    let groups = group_hits_by_file(&paged_hits);

    SearchResponse {
        total: capped_total as u64,
        truncated,
        hits: paged_hits,
        groups,
        coverage,
        degraded,
        took_ms: started.elapsed().as_millis() as u64,
    }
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
