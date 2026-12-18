use std::collections::HashSet;

use crate::search::lexical::fold::fold_text;
use crate::search::lexical::pinyin::title_to_pinyin;
use crate::storage::lex::TopicLexRecord;

pub const LEX_VERSION: i32 = 1;

pub const CHANNEL_TITLE: char = 't';
pub const CHANNEL_NOTES: char = 'n';
pub const CHANNEL_LABELS: char = 'l';
pub const CHANNEL_PINYIN_FULL: char = 'p';
pub const CHANNEL_PINYIN_INIT: char = 'i';

pub const LABEL_SEPARATOR: &str = "\x1F";

#[inline]
pub fn encode_unigram(prefix: char, ch: char) -> String {
    format!("{prefix}{:06x}", ch as u32)
}

#[inline]
pub fn encode_bigram(prefix: char, a: char, b: char) -> String {
    format!("{prefix}{:06x}{:06x}", a as u32, b as u32)
}

/// Encodes folded text into pure ASCII unigram + adjacent bigram FTS5 terms.
pub fn encode_field_terms(
    prefix: char,
    folded: &str,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let chars: Vec<char> = folded.chars().collect();
    for &ch in &chars {
        let term = encode_unigram(prefix, ch);
        if seen.insert(term.clone()) {
            out.push(term);
        }
    }
    for win in chars.windows(2) {
        let term = encode_bigram(prefix, win[0], win[1]);
        if seen.insert(term.clone()) {
            out.push(term);
        }
    }
}

/// Encodes a query into FTS5 lookup terms for a given channel prefix.
/// Single-char queries emit 1 unigram term; >=2-char queries emit adjacent bigram terms.
pub fn encode_query_terms(prefix: char, query_folded: &str) -> Vec<String> {
    let chars: Vec<char> = query_folded.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    if chars.len() == 1 {
        return vec![encode_unigram(prefix, chars[0])];
    }
    let mut terms = Vec::with_capacity(chars.len() - 1);
    let mut seen = HashSet::with_capacity(chars.len() - 1);
    for win in chars.windows(2) {
        let term = encode_bigram(prefix, win[0], win[1]);
        if seen.insert(term.clone()) {
            terms.push(term);
        }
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
    let py = title_to_pinyin(title);

    let mut terms = Vec::new();
    let mut seen = HashSet::new();
    encode_field_terms(CHANNEL_TITLE, &title_fold, &mut terms, &mut seen);
    encode_field_terms(CHANNEL_NOTES, &notes_fold, &mut terms, &mut seen);
    for label in &labels_folded {
        encode_field_terms(CHANNEL_LABELS, label, &mut terms, &mut seen);
    }
    encode_field_terms(CHANNEL_PINYIN_FULL, &py.full, &mut terms, &mut seen);
    encode_field_terms(CHANNEL_PINYIN_INIT, &py.initials, &mut terms, &mut seen);

    let record = TopicLexRecord {
        topic_pk,
        title_fold,
        notes_fold,
        labels_fold,
        pinyin_full: py.full,
        pinyin_init: py.initials,
        lex_version: LEX_VERSION,
    };

    (record, terms.join(" "))
}
