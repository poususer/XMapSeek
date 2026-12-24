use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use rusqlite::types::Value as SqlValue;
use rusqlite::{params_from_iter, Connection};

use crate::dto::{Id, MatchBy, PathFilter};
use crate::error::{AppError, ErrorCode};
use crate::search::lexical::encode::LABEL_SEPARATOR;
use crate::search::lexical::fold::{find_utf16_ranges, first_char_offset, fold_text};
use crate::search::lexical::pinyin::{find_pinyin_utf16_ranges, title_to_pinyin};
use crate::search::retriever::{CancelToken, RankedNode, ScopedQuery};
use crate::search::scope::{build_snippet, parse_labels_json, split_breadcrumb};

/// Maximum eligible topics kept in the compact in-memory lexical index.
/// Larger corpora transparently fall back to SQLite FTS5.
pub const MAX_IN_MEMORY_INDEX_TOPICS: usize = 250_000;

const CH_TITLE: u8 = 0;
const CH_LABELS: u8 = 1;
const CH_NOTES: u8 = 2;
const CH_PY_FULL: u8 = 3;
const CH_PY_INIT: u8 = 4;

const MASK_EXACT: u8 = 1 << 0;
const MASK_SUBSTRING: u8 = 1 << 1;
const MASK_LABEL: u8 = 1 << 2;
const MASK_NOTES: u8 = 1 << 3;
const MASK_PY_FULL: u8 = 1 << 4;
const MASK_PY_INIT: u8 = 1 << 5;

#[inline]
fn pack_uni_key(ch_id: u8, c: char) -> u64 {
    ((ch_id as u64) << 48) | (c as u64)
}

#[inline]
fn pack_bi_key(ch_id: u8, a: char, b: char) -> u64 {
    (1u64 << 63) | ((ch_id as u64) << 48) | ((a as u64) << 21) | (b as u64)
}

#[derive(Clone, Copy)]
struct DocEntry {
    topic_pk: i64,
    file_id: Id,
    dir_id: Id,
    subdir_id: u32,
    title_off: u32,
    title_len: u32,
    labels_off: u32,
    labels_len: u32,
    notes_off: u32,
    notes_len: u32,
    py_full_off: u32,
    py_full_len: u32,
    py_init_off: u32,
    py_init_len: u32,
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
    #[inline]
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

#[derive(Clone, Copy)]
struct ScoredDoc {
    tier: MatchTier,
    first_pos: usize,
    field_len: usize,
    topic_pk: i64,
    matched_mask: u8,
}

impl PartialEq for ScoredDoc {
    fn eq(&self, other: &Self) -> bool {
        self.topic_pk == other.topic_pk
            && self.tier == other.tier
            && self.first_pos == other.first_pos
            && self.field_len == other.field_len
    }
}
impl Eq for ScoredDoc {}

// Max-heap ordering: WORST candidate sits at top so we can evict it when heap.len() > limit.
impl Ord for ScoredDoc {
    fn cmp(&self, other: &Self) -> Ordering {
        self.tier
            .cmp(&other.tier)
            .then_with(|| self.first_pos.cmp(&other.first_pos))
            .then_with(|| self.field_len.cmp(&other.field_len))
            .then_with(|| self.topic_pk.cmp(&other.topic_pk))
    }
}

impl PartialOrd for ScoredDoc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Compact, arena-backed in-memory lexical & pinyin inverted index synchronized with SQLite
/// via `(write_gen, PRAGMA data_version)`.
pub struct LexicalIndex {
    pub write_gen: u64,
    pub data_version: i64,
    pub has_fts_index: bool,
    arena: String,
    docs: Vec<DocEntry>,
    subdirs: HashMap<String, u32>,
    postings: HashMap<u64, Vec<u32>>,
    by_dir: HashMap<Id, u64>,
    by_dir_subdir: HashMap<(Id, u32), u64>,
    by_file: HashMap<Id, u64>,
    file_scope: HashMap<Id, (Id, u32)>,
}

pub struct IndexSearchOutput {
    pub total_untruncated: usize,
    pub nodes: Vec<RankedNode>,
    pub eligible: u64,
    pub degraded_fallback: bool,
}

enum ScopeMatcher {
    All,
    Empty,
    File(Id),
    Filters(Vec<(Id, Option<u32>)>),
}

impl ScopeMatcher {
    #[inline]
    fn matches(&self, doc: &DocEntry) -> bool {
        match self {
            Self::All => true,
            Self::Empty => false,
            Self::File(fid) => doc.file_id == *fid,
            Self::Filters(list) => list
                .iter()
                .any(|&(did, sub)| doc.dir_id == did && sub.is_none_or(|s| s == doc.subdir_id)),
        }
    }
}

impl LexicalIndex {
    /// Builds a fresh compact index snapshot from SQLite. Returns `Ok(None)` if eligible topic
    /// count exceeds `MAX_IN_MEMORY_INDEX_TOPICS`.
    pub fn build(
        conn: &Connection,
        write_gen: u64,
        data_version: i64,
    ) -> Result<Option<Self>, AppError> {
        let eligible_count: i64 = conn.query_row(
            "SELECT COUNT(*)
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             WHERE d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'",
            [],
            |r| r.get(0),
        )?;
        let eligible_usize = eligible_count.max(0) as usize;
        if eligible_usize > MAX_IN_MEMORY_INDEX_TOPICS {
            return Ok(None);
        }

        let has_lex = eligible_usize > 0
            || conn
                .query_row("SELECT EXISTS(SELECT 1 FROM topic_lex)", [], |r| {
                    r.get::<_, bool>(0)
                })
                .unwrap_or(false);
        let has_fts_index = if !has_lex {
            true
        } else {
            conn.query_row("SELECT EXISTS(SELECT 1 FROM topics_fts)", [], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap_or(false)
        };

        let mut arena = String::with_capacity(eligible_usize.saturating_mul(72));
        let mut docs = Vec::with_capacity(eligible_usize);
        let mut subdirs: HashMap<String, u32> = HashMap::new();
        let mut postings: HashMap<u64, Vec<u32>> =
            HashMap::with_capacity(eligible_usize.saturating_mul(2).min(131_072));
        let mut by_dir: HashMap<Id, u64> = HashMap::new();
        let mut by_dir_subdir: HashMap<(Id, u32), u64> = HashMap::new();
        let mut by_file: HashMap<Id, u64> = HashMap::new();
        let mut file_scope: HashMap<Id, (Id, u32)> = HashMap::new();

        let mut stmt = conn.prepare_cached(
            "SELECT t.id, t.file_id, f.dir_id, f.subdir,
                    lx.title_fold, lx.labels_fold, lx.notes_fold, lx.pinyin_full, lx.pinyin_init
             FROM topics t
             JOIN files f ON f.id = t.file_id
             JOIN directories d ON d.id = f.dir_id
             JOIN topic_lex lx ON lx.topic_pk = t.id
             WHERE d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'
             ORDER BY t.id ASC",
        )?;

        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let topic_pk: i64 = row.get(0)?;
            let file_id: Id = row.get(1)?;
            let dir_id: Id = row.get(2)?;
            let subdir_str = row.get_ref(3)?.as_str().unwrap_or("");
            let subdir_id = if let Some(&id) = subdirs.get(subdir_str) {
                id
            } else {
                let next = subdirs.len() as u32;
                subdirs.insert(subdir_str.to_string(), next);
                next
            };

            let doc_idx = docs.len() as u32;

            let title_s = row.get_ref(4)?.as_str().unwrap_or("");
            let labels_s = row.get_ref(5)?.as_str().unwrap_or("");
            let notes_s = row.get_ref(6)?.as_str().unwrap_or("");
            let py_full_s = row.get_ref(7)?.as_str().unwrap_or("");
            let py_init_s = row.get_ref(8)?.as_str().unwrap_or("");

            let title_off = arena.len() as u32;
            arena.push_str(title_s);
            let title_len = title_s.len() as u32;

            let labels_off = arena.len() as u32;
            arena.push_str(labels_s);
            let labels_len = labels_s.len() as u32;

            let notes_off = arena.len() as u32;
            arena.push_str(notes_s);
            let notes_len = notes_s.len() as u32;

            let py_full_off = arena.len() as u32;
            arena.push_str(py_full_s);
            let py_full_len = py_full_s.len() as u32;

            let py_init_off = arena.len() as u32;
            arena.push_str(py_init_s);
            let py_init_len = py_init_s.len() as u32;

            // Index postings directly from borrowed SQLite string slices (zero intermediate Strings).
            // Because `doc_idx` strictly increases, `last() != Some(&doc_idx)` deduplicates in O(1).
            index_field_postings(CH_TITLE, title_s, doc_idx, &mut postings);
            if !labels_s.is_empty() {
                for lbl in labels_s.split(LABEL_SEPARATOR) {
                    if !lbl.is_empty() {
                        index_field_postings(CH_LABELS, lbl, doc_idx, &mut postings);
                    }
                }
            }
            index_field_postings(CH_NOTES, notes_s, doc_idx, &mut postings);
            index_field_postings(CH_PY_FULL, py_full_s, doc_idx, &mut postings);
            index_field_postings(CH_PY_INIT, py_init_s, doc_idx, &mut postings);

            docs.push(DocEntry {
                topic_pk,
                file_id,
                dir_id,
                subdir_id,
                title_off,
                title_len,
                labels_off,
                labels_len,
                notes_off,
                notes_len,
                py_full_off,
                py_full_len,
                py_init_off,
                py_init_len,
            });

            *by_dir.entry(dir_id).or_insert(0) += 1;
            *by_dir_subdir.entry((dir_id, subdir_id)).or_insert(0) += 1;
            *by_file.entry(file_id).or_insert(0) += 1;
            file_scope.entry(file_id).or_insert((dir_id, subdir_id));
        }

        Ok(Some(Self {
            write_gen,
            data_version,
            has_fts_index,
            arena,
            docs,
            subdirs,
            postings,
            by_dir,
            by_dir_subdir,
            by_file,
            file_scope,
        }))
    }

    #[inline]
    fn slice(&self, off: u32, len: u32) -> &str {
        let s = off as usize;
        &self.arena[s..s + len as usize]
    }

    fn build_scope_matcher(
        &self,
        path_filters: Option<&[PathFilter]>,
        file_id: Option<Id>,
    ) -> ScopeMatcher {
        let filters = match path_filters {
            Some(list) if !list.is_empty() => {
                let mut resolved = Vec::with_capacity(list.len());
                for pf in list {
                    if let Some(ref sub) = pf.subdir {
                        let sub_lc = sub.to_lowercase();
                        if let Some(&sid) = self.subdirs.get(&sub_lc) {
                            resolved.push((pf.dir_id, Some(sid)));
                        }
                    } else if self.by_dir.contains_key(&pf.dir_id) {
                        resolved.push((pf.dir_id, None));
                    }
                }
                if resolved.is_empty() {
                    return ScopeMatcher::Empty;
                }
                Some(resolved)
            }
            _ => None,
        };

        match (file_id, filters) {
            (None, None) => ScopeMatcher::All,
            (Some(fid), None) => {
                if self.by_file.contains_key(&fid) {
                    ScopeMatcher::File(fid)
                } else {
                    ScopeMatcher::Empty
                }
            }
            (None, Some(f)) => ScopeMatcher::Filters(f),
            (Some(fid), Some(f)) => {
                if let Some(&(f_dir, f_sub)) = self.file_scope.get(&fid) {
                    if f.iter()
                        .any(|&(did, sub)| did == f_dir && sub.is_none_or(|s| s == f_sub))
                    {
                        ScopeMatcher::File(fid)
                    } else {
                        ScopeMatcher::Empty
                    }
                } else {
                    ScopeMatcher::Empty
                }
            }
        }
    }

    pub fn count_eligible(&self, path_filters: Option<&[PathFilter]>, file_id: Option<Id>) -> u64 {
        match self.build_scope_matcher(path_filters, file_id) {
            ScopeMatcher::All => self.docs.len() as u64,
            ScopeMatcher::Empty => 0,
            ScopeMatcher::File(fid) => self.by_file.get(&fid).copied().unwrap_or(0),
            ScopeMatcher::Filters(list) => {
                // Deduplicate overlapping filters (e.g. dir + dir/subdir).
                let mut whole_dirs: Vec<Id> = Vec::new();
                let mut seen_sub: Vec<(Id, u32)> = Vec::new();
                let mut total = 0u64;
                for &(did, sub) in &list {
                    if sub.is_none() && !whole_dirs.contains(&did) {
                        whole_dirs.push(did);
                        total += self.by_dir.get(&did).copied().unwrap_or(0);
                    }
                }
                for &(did, sub) in &list {
                    if let Some(sid) = sub {
                        if !whole_dirs.contains(&did) && !seen_sub.contains(&(did, sid)) {
                            seen_sub.push((did, sid));
                            total += self.by_dir_subdir.get(&(did, sid)).copied().unwrap_or(0);
                        }
                    }
                }
                total
            }
        }
    }

    /// Executes a lexical + pinyin search over the in-memory index and hydrates ONLY
    /// `hydrate_offset..hydrate_offset+hydrate_limit` winning rows from `conn`.
    pub fn search(
        &self,
        conn: &Connection,
        q: &ScopedQuery<'_>,
        max_candidates_cap: usize,
        hydrate_offset: usize,
        hydrate_limit: usize,
    ) -> Result<IndexSearchOutput, AppError> {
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
        let eligible = self.count_eligible(q.path_filters, q.file_id);
        let degraded_fallback = !self.has_fts_index;

        if eligible == 0 || self.docs.is_empty() {
            return Ok(IndexSearchOutput {
                total_untruncated: 0,
                nodes: Vec::new(),
                eligible,
                degraded_fallback,
            });
        }

        let scope = self.build_scope_matcher(q.path_filters, q.file_id);
        let q_chars: Vec<char> = q_fold.chars().collect();
        let keep_top = hydrate_offset
            .saturating_add(hydrate_limit)
            .min(max_candidates_cap)
            .max(1);

        // Channel scan order strictly matches MatchTier priority so lower-tier channels can be
        // skipped once `total_matched > max_candidates_cap` and `heap` is full of strictly better tiers.
        let channels: &[(u8, MatchTier)] = if is_ascii_alnum {
            &[
                (CH_TITLE, MatchTier::Substring),
                (CH_LABELS, MatchTier::Label),
                (CH_NOTES, MatchTier::Notes),
                (CH_PY_FULL, MatchTier::FullPinyin),
                (CH_PY_INIT, MatchTier::Initials),
            ]
        } else {
            &[
                (CH_TITLE, MatchTier::Substring),
                (CH_LABELS, MatchTier::Label),
                (CH_NOTES, MatchTier::Notes),
            ]
        };

        let mut seen_bits = vec![0u64; self.docs.len().div_ceil(64)];
        let mut heap: BinaryHeap<ScoredDoc> = BinaryHeap::with_capacity(keep_top + 1);
        let mut total_matched = 0usize;
        let mut intersect_buf: Vec<u32> = Vec::new();
        let mut check_counter = 0usize;

        for &(ch_id, ch_best_tier) in channels {
            if q.is_cancelled() {
                return Err(AppError::new(
                    ErrorCode::Cancelled,
                    "Search request cancelled",
                ));
            }

            // Early channel pruning: if we already exceeded MAX_CANDIDATES and every slot in
            // our top-K heap has a strictly better tier than this channel can ever produce,
            // no unseen document from this channel can enter top-K or change capped total/truncated.
            if total_matched > max_candidates_cap
                && heap.len() >= keep_top
                && heap.peek().is_some_and(|worst| worst.tier < ch_best_tier)
            {
                break;
            }

            let Some(candidates) = self.channel_candidates(ch_id, &q_chars, &mut intersect_buf)
            else {
                continue;
            };

            for &doc_idx in candidates {
                check_counter += 1;
                if (check_counter & 0x3FF) == 0 && q.is_cancelled() {
                    return Err(AppError::new(
                        ErrorCode::Cancelled,
                        "Search request cancelled",
                    ));
                }

                let word = (doc_idx as usize) >> 6;
                let bit = 1u64 << (doc_idx & 63);
                if (seen_bits[word] & bit) != 0 {
                    continue;
                }
                seen_bits[word] |= bit;

                let doc = &self.docs[doc_idx as usize];
                if !scope.matches(doc) {
                    continue;
                }

                if let Some(scored) = self.score_doc(doc, &q_fold, is_ascii_alnum) {
                    total_matched += 1;
                    if heap.len() < keep_top {
                        heap.push(scored);
                    } else if let Some(&worst) = heap.peek() {
                        if scored < worst {
                            heap.pop();
                            heap.push(scored);
                        }
                    }
                }
            }
        }

        if q.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::Cancelled,
                "Search request cancelled",
            ));
        }

        if heap.is_empty() {
            return Ok(IndexSearchOutput {
                total_untruncated: total_matched,
                nodes: Vec::new(),
                eligible,
                degraded_fallback,
            });
        }

        let mut winners = heap.into_vec();
        winners.sort();

        let page_start = hydrate_offset.min(winners.len());
        let page_end = hydrate_offset
            .saturating_add(hydrate_limit)
            .min(winners.len());
        let page_slice = &winners[page_start..page_end];

        let nodes = hydrate_scored_docs(
            conn,
            page_slice,
            page_start,
            &q_fold,
            is_ascii_alnum,
            &q.cancel,
        )?;

        Ok(IndexSearchOutput {
            total_untruncated: total_matched,
            nodes,
            eligible,
            degraded_fallback,
        })
    }

    fn channel_candidates<'a>(
        &'a self,
        ch_id: u8,
        q_chars: &[char],
        scratch: &'a mut Vec<u32>,
    ) -> Option<&'a [u32]> {
        if q_chars.is_empty() {
            return None;
        }
        if q_chars.len() == 1 {
            let list = self.postings.get(&pack_uni_key(ch_id, q_chars[0]))?;
            return Some(list.as_slice());
        }

        let mut lists: Vec<&[u32]> = Vec::with_capacity(q_chars.len() - 1);
        for win in q_chars.windows(2) {
            let list = self.postings.get(&pack_bi_key(ch_id, win[0], win[1]))?;
            lists.push(list.as_slice());
        }
        if lists.is_empty() {
            return None;
        }
        if lists.len() == 1 {
            return Some(lists[0]);
        }

        lists.sort_unstable_by_key(|l| l.len());
        scratch.clear();
        scratch.extend_from_slice(lists[0]);

        for other in &lists[1..] {
            intersect_sorted_in_place(scratch, other);
            if scratch.is_empty() {
                return None;
            }
        }
        Some(scratch.as_slice())
    }

    #[inline]
    fn score_doc(&self, doc: &DocEntry, q_fold: &str, is_ascii_alnum: bool) -> Option<ScoredDoc> {
        let mut mask = 0u8;
        let mut best: Option<(MatchTier, usize, usize)> = None;

        let title_fold = self.slice(doc.title_off, doc.title_len);
        if title_fold == q_fold {
            mask |= MASK_EXACT;
            let len = if title_fold.is_ascii() {
                title_fold.len()
            } else {
                title_fold.chars().count()
            };
            best = Some((MatchTier::Exact, 0, len));
        } else if let Some(pos) = first_char_offset(title_fold, q_fold) {
            mask |= MASK_SUBSTRING;
            let len = if title_fold.is_ascii() {
                title_fold.len()
            } else {
                title_fold.chars().count()
            };
            best = Some((MatchTier::Substring, pos, len));
        }

        let labels_fold = self.slice(doc.labels_off, doc.labels_len);
        if !labels_fold.is_empty() {
            let mut best_lbl: Option<(usize, usize)> = None;
            for lbl in labels_fold.split(LABEL_SEPARATOR) {
                if lbl.is_empty() {
                    continue;
                }
                if let Some(pos) = first_char_offset(lbl, q_fold) {
                    let len = if lbl.is_ascii() {
                        lbl.len()
                    } else {
                        lbl.chars().count()
                    };
                    if best_lbl.is_none_or(|b| (pos, len) < b) {
                        best_lbl = Some((pos, len));
                    }
                }
            }
            if let Some((pos, len)) = best_lbl {
                mask |= MASK_LABEL;
                if best.is_none() {
                    best = Some((MatchTier::Label, pos, len));
                }
            }
        }

        let notes_fold = self.slice(doc.notes_off, doc.notes_len);
        if !notes_fold.is_empty() {
            if let Some(pos) = first_char_offset(notes_fold, q_fold) {
                mask |= MASK_NOTES;
                if best.is_none() {
                    let len = if notes_fold.is_ascii() {
                        notes_fold.len()
                    } else {
                        notes_fold.chars().count()
                    };
                    best = Some((MatchTier::Notes, pos, len));
                }
            }
        }

        if is_ascii_alnum {
            let py_full = self.slice(doc.py_full_off, doc.py_full_len);
            if !py_full.is_empty() {
                if let Some(pos) = py_full.find(q_fold) {
                    mask |= MASK_PY_FULL;
                    if best.is_none() {
                        best = Some((MatchTier::FullPinyin, pos, py_full.len()));
                    }
                }
            }
            let py_init = self.slice(doc.py_init_off, doc.py_init_len);
            if !py_init.is_empty() {
                if let Some(pos) = py_init.find(q_fold) {
                    mask |= MASK_PY_INIT;
                    if best.is_none() {
                        best = Some((MatchTier::Initials, pos, py_init.len()));
                    }
                }
            }
        }

        let (tier, first_pos, field_len) = best?;
        Some(ScoredDoc {
            tier,
            first_pos,
            field_len,
            topic_pk: doc.topic_pk,
            matched_mask: mask,
        })
    }
}

#[inline]
fn index_field_postings(
    ch_id: u8,
    folded: &str,
    doc_idx: u32,
    postings: &mut HashMap<u64, Vec<u32>>,
) {
    if folded.is_empty() {
        return;
    }
    let mut prev: Option<char> = None;
    for ch in folded.chars() {
        let uni_list = postings.entry(pack_uni_key(ch_id, ch)).or_default();
        if uni_list.last() != Some(&doc_idx) {
            uni_list.push(doc_idx);
        }
        if let Some(a) = prev {
            let bi_list = postings.entry(pack_bi_key(ch_id, a, ch)).or_default();
            if bi_list.last() != Some(&doc_idx) {
                bi_list.push(doc_idx);
            }
        }
        prev = Some(ch);
    }
}

/// Intersects `dst` (sorted) with `other` (sorted) in-place, switching between galloping binary
/// search (when `other` is much larger) and linear two-pointer merge.
fn intersect_sorted_in_place(dst: &mut Vec<u32>, other: &[u32]) {
    if dst.is_empty() || other.is_empty() {
        dst.clear();
        return;
    }
    let mut write = 0usize;
    if other.len() > dst.len().saturating_mul(8) {
        let mut lo = 0usize;
        for i in 0..dst.len() {
            let target = dst[i];
            match other[lo..].binary_search(&target) {
                Ok(pos) => {
                    dst[write] = target;
                    write += 1;
                    lo += pos + 1;
                    if lo >= other.len() {
                        break;
                    }
                }
                Err(pos) => {
                    lo += pos;
                    if lo >= other.len() {
                        break;
                    }
                }
            }
        }
    } else {
        let (mut i, mut j) = (0usize, 0usize);
        while i < dst.len() && j < other.len() {
            let a = dst[i];
            let b = other[j];
            if a == b {
                dst[write] = a;
                write += 1;
                i += 1;
                j += 1;
            } else if a < b {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    dst.truncate(write);
}

fn mask_to_match_by(mask: u8) -> Vec<MatchBy> {
    let mut out = Vec::with_capacity(mask.count_ones() as usize);
    if (mask & MASK_EXACT) != 0 {
        out.push(MatchBy::Exact);
    }
    if (mask & MASK_SUBSTRING) != 0 {
        out.push(MatchBy::Substring);
    }
    if (mask & MASK_LABEL) != 0 {
        out.push(MatchBy::Label);
    }
    if (mask & MASK_NOTES) != 0 {
        out.push(MatchBy::Notes);
    }
    if (mask & MASK_PY_FULL) != 0 {
        out.push(MatchBy::FullPinyin);
    }
    if (mask & MASK_PY_INIT) != 0 {
        out.push(MatchBy::Initials);
    }
    out
}

fn hydrate_scored_docs(
    conn: &Connection,
    winners: &[ScoredDoc],
    rank_offset: usize,
    q_fold: &str,
    is_ascii_alnum: bool,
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

    struct HydratedRow {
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
    }

    let mut by_pk: HashMap<i64, HydratedRow> = HashMap::with_capacity(winners.len());
    for chunk in winners.chunks(400) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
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
            params_from_iter(chunk.iter().map(|w| SqlValue::Integer(w.topic_pk))),
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    HydratedRow {
                        file_id: r.get(1)?,
                        dir_id: r.get(2)?,
                        file_name: r.get(3)?,
                        rel_path: r.get(4)?,
                        file_status: r.get(5)?,
                        topic_id: r.get(6)?,
                        title: r.get(7)?,
                        notes_plain: r.get(8)?,
                        labels_json: r.get(9)?,
                        sheet_title: r.get(10)?,
                        breadcrumb: r.get(11)?,
                        depth: r.get(12)?,
                    },
                ))
            },
        )?;
        for row in rows {
            let (pk, data) = row?;
            by_pk.insert(pk, data);
        }
    }

    let mut out = Vec::with_capacity(winners.len());
    for (idx, w) in winners.iter().enumerate() {
        let Some(row) = by_pk.remove(&w.topic_pk) else {
            continue;
        };
        let title_ranges = if (w.matched_mask & (MASK_EXACT | MASK_SUBSTRING)) != 0 {
            find_utf16_ranges(&row.title, q_fold)
        } else if is_ascii_alnum && (w.matched_mask & (MASK_PY_FULL | MASK_PY_INIT)) != 0 {
            let py = title_to_pinyin(&row.title);
            let full_ranges = if (w.matched_mask & MASK_PY_FULL) != 0 {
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

        let score = (w.tier.base_score()
            - (w.first_pos as f64) * 0.01
            - (w.field_len as f64) * 0.0001
            - (w.topic_pk as f64) * 1e-9)
            .max(0.001);

        out.push(RankedNode {
            topic_pk: w.topic_pk,
            file_id: row.file_id,
            dir_id: row.dir_id,
            file_name: row.file_name,
            rel_path: row.rel_path,
            file_stale: row.file_status == "stale",
            topic_id: row.topic_id,
            title: row.title,
            title_ranges,
            snippet: build_snippet(&row.notes_plain),
            labels: parse_labels_json(&row.labels_json),
            sheet_title: row.sheet_title,
            breadcrumb: split_breadcrumb(&row.breadcrumb),
            depth: row.depth.max(0) as u32,
            matched_by: mask_to_match_by(w.matched_mask),
            score,
            rank: (rank_offset + idx + 1) as u32,
        });
    }

    Ok(out)
}
