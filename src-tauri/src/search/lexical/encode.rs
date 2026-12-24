use std::collections::HashSet;

use crate::search::lexical::fold::fold_text;
use crate::search::lexical::pinyin::title_to_pinyin_strings;
use crate::storage::lex::TopicLexRecord;

pub const LEX_VERSION: i32 = 1;

pub const CHANNEL_TITLE: char = 't';
pub const CHANNEL_NOTES: char = 'n';
pub const CHANNEL_LABELS: char = 'l';
pub const CHANNEL_PINYIN_FULL: char = 'p';
pub const CHANNEL_PINYIN_INIT: char = 'i';

pub const LABEL_SEPARATOR: &str = "\x1F";

const HEX: &[u8; 16] = b"0123456789abcdef";

#[inline]
fn push_hex6(out: &mut String, val: u32) {
    let bytes = [
        HEX[((val >> 20) & 0xf) as usize],
        HEX[((val >> 16) & 0xf) as usize],
        HEX[((val >> 12) & 0xf) as usize],
        HEX[((val >> 8) & 0xf) as usize],
        HEX[((val >> 4) & 0xf) as usize],
        HEX[(val & 0xf) as usize],
    ];
    // SAFETY: `HEX` contains only ASCII bytes.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes) });
}

#[inline]
fn pack_unigram(prefix: char, ch: char) -> u64 {
    ((prefix as u64) << 48) | (ch as u64)
}

#[inline]
fn pack_bigram(prefix: char, a: char, b: char) -> u64 {
    (1u64 << 63) | ((prefix as u64) << 48) | ((a as u64) << 21) | (b as u64)
}

#[inline]
pub fn encode_unigram(prefix: char, ch: char) -> String {
    let mut s = String::with_capacity(7);
    s.push(prefix);
    push_hex6(&mut s, ch as u32);
    s
}

#[inline]
pub fn encode_bigram(prefix: char, a: char, b: char) -> String {
    let mut s = String::with_capacity(13);
    s.push(prefix);
    push_hex6(&mut s, a as u32);
    push_hex6(&mut s, b as u32);
    s
}

/// Encodes folded text directly into a space-delimited FTS5 buffer without per-term heap allocations.
fn encode_field_into_buf(prefix: char, folded: &str, out: &mut String, seen: &mut HashSet<u64>) {
    if folded.is_empty() {
        return;
    }
    let mut prev: Option<char> = None;
    for ch in folded.chars() {
        if seen.insert(pack_unigram(prefix, ch)) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push(prefix);
            push_hex6(out, ch as u32);
        }
        if let Some(a) = prev {
            if seen.insert(pack_bigram(prefix, a, ch)) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push(prefix);
                push_hex6(out, a as u32);
                push_hex6(out, ch as u32);
            }
        }
        prev = Some(ch);
    }
}

/// Encodes folded text into pure ASCII unigram + adjacent bigram FTS5 terms.
pub fn encode_field_terms(
    prefix: char,
    folded: &str,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let mut prev: Option<char> = None;
    for ch in folded.chars() {
        let uni = encode_unigram(prefix, ch);
        if seen.insert(uni.clone()) {
            out.push(uni);
        }
        if let Some(a) = prev {
            let bi = encode_bigram(prefix, a, ch);
            if seen.insert(bi.clone()) {
                out.push(bi);
            }
        }
        prev = Some(ch);
    }
}

/// Encodes a query into FTS5 lookup terms for a given channel prefix.
/// Single-char queries emit 1 unigram term; >=2-char queries emit adjacent bigram terms.
pub fn encode_query_terms(prefix: char, query_folded: &str) -> Vec<String> {
    let mut iter = query_folded.chars();
    let Some(first) = iter.next() else {
        return Vec::new();
    };
    let Some(second) = iter.next() else {
        return vec![encode_unigram(prefix, first)];
    };

    let mut terms = Vec::with_capacity(query_folded.len());
    let mut seen = HashSet::with_capacity(query_folded.len());
    let mut prev = first;
    for cur in std::iter::once(second).chain(iter) {
        if seen.insert(pack_bigram(prefix, prev, cur)) {
            terms.push(encode_bigram(prefix, prev, cur));
        }
        prev = cur;
    }
    terms
}

/// Builds an FTS5 `MATCH` expression exclusively from internal `[a-z0-9]` encoded terms.
pub fn build_fts_match_expr(terms: &[String]) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    Some(terms.join(" AND "))
}

/// Computes `topic_lex` projection and `topics_fts.terms` for a topic.
pub fn build_topic_lex_and_fts(
    topic_pk: i64,
    title: &str,
    notes_plain: &str,
    labels: &[String],
) -> (TopicLexRecord, String) {
    let title_fold = fold_text(title);
    let notes_fold = fold_text(notes_plain);
    let labels_folded: Vec<String> = labels
        .iter()
        .map(|l| fold_text(l))
        .filter(|l| !l.is_empty())
        .collect();
    let labels_fold = labels_folded.join(LABEL_SEPARATOR);
    let (pinyin_full, pinyin_init) = title_to_pinyin_strings(title);

    let est_chars = title_fold.len()
        + notes_fold.len()
        + labels_fold.len()
        + pinyin_full.len()
        + pinyin_init.len();
    let mut fts_buf = String::with_capacity(est_chars.saturating_mul(14));
    let mut seen: HashSet<u64> = HashSet::with_capacity(est_chars.saturating_mul(2).min(4096));

    encode_field_into_buf(CHANNEL_TITLE, &title_fold, &mut fts_buf, &mut seen);
    encode_field_into_buf(CHANNEL_NOTES, &notes_fold, &mut fts_buf, &mut seen);
    for label in &labels_folded {
        encode_field_into_buf(CHANNEL_LABELS, label, &mut fts_buf, &mut seen);
    }
    encode_field_into_buf(CHANNEL_PINYIN_FULL, &pinyin_full, &mut fts_buf, &mut seen);
    encode_field_into_buf(CHANNEL_PINYIN_INIT, &pinyin_init, &mut fts_buf, &mut seen);

    let record = TopicLexRecord {
        topic_pk,
        title_fold,
        notes_fold,
        labels_fold,
        pinyin_full,
        pinyin_init,
        lex_version: LEX_VERSION,
    };

    (record, fts_buf)
}
