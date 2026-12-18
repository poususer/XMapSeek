use std::collections::HashMap;

use crate::dto::MatchBy;
use crate::search::retriever::RankedNode;

pub const RRF_K: f64 = 60.0;
pub const RRF_CHANNEL_TOP_N: usize = 200;

/// Fuses lexical and semantic candidate lists with Reciprocal Rank Fusion (`k = 60`,
/// top 200 distinct nodes per channel).
///
/// Tie-break rule (`design.md §5.2`):
/// 1. Descending RRF score
/// 2. Ascending lexical rank (present beats absent)
/// 3. Ascending semantic rank (present beats absent)
/// 4. Ascending `topics.id` (`topic_pk`)
///
/// When only one channel is non-empty, preserves that channel's exact relative order.
pub fn fuse_rrf(
    lexical: Vec<RankedNode>,
    semantic: Vec<RankedNode>,
    channel_limit: usize,
) -> Vec<RankedNode> {
    let cap = channel_limit.max(1);
    if lexical.is_empty() && semantic.is_empty() {
        return Vec::new();
    }
    if semantic.is_empty() {
        return lexical
            .into_iter()
            .enumerate()
            .map(|(i, mut n)| {
                n.rank = (i + 1) as u32;
                n
            })
            .collect();
    }
    if lexical.is_empty() {
        return semantic
            .into_iter()
            .enumerate()
            .map(|(i, mut n)| {
                n.rank = (i + 1) as u32;
                n
            })
            .collect();
    }

    struct Acc {
        node: RankedNode,
        rrf_score: f64,
        lex_rank: Option<u32>,
        sem_rank: Option<u32>,
    }

    let mut by_pk: HashMap<i64, Acc> = HashMap::new();

    for (idx, mut node) in lexical.into_iter().take(cap).enumerate() {
        let rank = (idx + 1) as u32;
        node.rank = rank;
        let rrf = 1.0 / (RRF_K + rank as f64);
        by_pk.entry(node.topic_pk).or_insert(Acc {
            node,
            rrf_score: rrf,
            lex_rank: Some(rank),
            sem_rank: None,
        });
    }

    for (idx, mut node) in semantic.into_iter().take(cap).enumerate() {
        let rank = (idx + 1) as u32;
        let rrf = 1.0 / (RRF_K + rank as f64);
        match by_pk.get_mut(&node.topic_pk) {
            Some(existing) => {
                if existing.sem_rank.is_none() {
                    existing.sem_rank = Some(rank);
                    existing.rrf_score += rrf;
                    if !existing.node.matched_by.contains(&MatchBy::Semantic) {
                        existing.node.matched_by.push(MatchBy::Semantic);
                    }
                }
            }
            None => {
                node.rank = rank;
                if !node.matched_by.contains(&MatchBy::Semantic) {
                    node.matched_by.push(MatchBy::Semantic);
                }
                by_pk.insert(
                    node.topic_pk,
                    Acc {
                        node,
                        rrf_score: rrf,
                        lex_rank: None,
                        sem_rank: Some(rank),
                    },
                );
            }
        }
    }

    let mut merged: Vec<Acc> = by_pk.into_values().collect();
    merged.sort_by(|a, b| {
        b.rrf_score
            .total_cmp(&a.rrf_score)
            .then_with(|| {
                a.lex_rank
                    .unwrap_or(u32::MAX)
                    .cmp(&b.lex_rank.unwrap_or(u32::MAX))
            })
            .then_with(|| {
                a.sem_rank
                    .unwrap_or(u32::MAX)
                    .cmp(&b.sem_rank.unwrap_or(u32::MAX))
            })
            .then_with(|| a.node.topic_pk.cmp(&b.node.topic_pk))
    });

    merged
        .into_iter()
        .enumerate()
        .map(|(i, mut acc)| {
            acc.node.score = acc.rrf_score;
            acc.node.rank = (i + 1) as u32;
            acc.node
        })
        .collect()
}
