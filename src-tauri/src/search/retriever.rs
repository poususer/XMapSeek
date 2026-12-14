use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::dto::{Id, MatchBy, PathFilter};
use crate::error::AppError;

#[derive(Debug, Clone, Default)]
pub struct SearchCancellation {
    latest_seq: Arc<AtomicU64>,
}

impl SearchCancellation {
    pub fn new() -> Self {
        Self {
            latest_seq: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Registers a new cancellable request and returns its token, cancelling older tokens.
    pub fn next_token(&self) -> CancelToken {
        let seq = self.latest_seq.fetch_add(1, Ordering::SeqCst) + 1;
        CancelToken {
            latest_seq: Arc::clone(&self.latest_seq),
            seq,
        }
    }

    pub fn noop_token() -> CancelToken {
        CancelToken {
            latest_seq: Arc::new(AtomicU64::new(0)),
            seq: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CancelToken {
    latest_seq: Arc<AtomicU64>,
    seq: u64,
}

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        self.seq != 0 && self.latest_seq.load(Ordering::SeqCst) != self.seq
    }
}

#[derive(Debug, Clone)]
pub struct ScopedQuery<'a> {
    pub query: &'a str,
    pub path_filters: Option<&'a [PathFilter]>,
    pub file_id: Option<Id>,
    pub cancel: CancelToken,
    pub force_sequential_fallback: bool,
}

impl<'a> ScopedQuery<'a> {
    pub fn new(query: &'a str) -> Self {
        Self {
            query,
            path_filters: None,
            file_id: None,
            cancel: SearchCancellation::noop_token(),
            force_sequential_fallback: false,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankedNode {
    pub topic_pk: i64,
    pub file_id: Id,
    pub dir_id: Id,
    pub file_name: String,
    pub rel_path: String,
    pub file_stale: bool,
    pub topic_id: String,
    pub title: String,
    pub title_ranges: Vec<[u32; 2]>,
    pub snippet: String,
    pub labels: Vec<String>,
    pub sheet_title: String,
    pub breadcrumb: Vec<String>,
    pub depth: u32,
    pub matched_by: Vec<MatchBy>,
    pub score: f64,
    pub rank: u32,
}

pub trait Retriever {
    fn retrieve(&self, q: &ScopedQuery<'_>) -> Result<Vec<RankedNode>, AppError>;
}
