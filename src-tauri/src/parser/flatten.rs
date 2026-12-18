use std::collections::HashSet;

use sha2::{Digest, Sha256};

use crate::dto::TopicKind;
use crate::error::{AppError, ErrorCode};
use crate::parser::limits::ParserLimits;
use crate::parser::{ParsedFile, ParsedTopic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlattenedTopic {
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub sheet_id: String,
    pub sheet_title: String,
    pub sheet_ordinal: i32,
    pub kind: TopicKind,
    pub title: String,
    pub notes_plain: String,
    pub labels: Vec<String>,
    pub depth: i32,
    pub sort_order: i32,
    pub breadcrumb: String,
    pub lex_hash: String,
    pub embed_text: String,
    pub embed_hash: String,
}

pub fn flatten_parsed_file(
    file_stem: &str,
    parsed: &ParsedFile,
    limits: &ParserLimits,
) -> Result<Vec<FlattenedTopic>, AppError> {
    if parsed.sheets.is_empty() {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "Parsed file has no sheets",
        ));
    }

    let mut out = Vec::new();
    let mut seen_ids = HashSet::new();

    for sheet in &parsed.sheets {
        let sheet_id = if sheet.id.trim().is_empty() {
            format!("~sheet.{}", sheet.ordinal)
        } else {
            sheet.id.clone()
        };
        let mut ancestor_titles: Vec<&str> = Vec::new();
        let mut path_chain = vec![0usize];

        flatten_node(
            file_stem,
            &sheet_id,
            &sheet.title,
            sheet.ordinal as i32,
            None,
            &sheet.root,
            0,
            0,
            &mut path_chain,
            &mut ancestor_titles,
            &mut seen_ids,
            limits,
            &mut out,
        )?;
    }

    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn flatten_node<'a>(
    file_stem: &str,
    sheet_id: &str,
    sheet_title: &str,
    sheet_ordinal: i32,
    parent_topic_id: Option<&str>,
    node: &'a ParsedTopic,
    depth: usize,
    sort_order: usize,
    path_chain: &mut Vec<usize>,
    ancestor_titles: &mut Vec<&'a str>,
    seen_ids: &mut HashSet<String>,
    limits: &ParserLimits,
    out: &mut Vec<FlattenedTopic>,
) -> Result<(), AppError> {
    if depth > limits.max_topic_depth {
        return Ok(());
    }
    if out.len() >= limits.max_topics_per_file {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "Flattened topic count exceeds limit",
        ));
    }

    let topic_id = allocate_unique_id(&node.id, sheet_ordinal, path_chain, seen_ids);

    let mut breadcrumb_parts = Vec::with_capacity(2 + ancestor_titles.len());
    breadcrumb_parts.push(sheet_title);
    breadcrumb_parts.extend(ancestor_titles.iter().copied());
    breadcrumb_parts.push(node.title.as_str());
    let breadcrumb = breadcrumb_parts.join("\x1F");

    let lex_hash = compute_lex_hash(&node.title, &node.notes_plain, &node.labels);
    let embed_text = build_embed_text_v1(
        file_stem,
        sheet_title,
        ancestor_titles,
        &node.title,
        &node.notes_plain,
        &node.labels,
    );
    let embed_hash = compute_embed_hash(&embed_text);

    out.push(FlattenedTopic {
        topic_id: topic_id.clone(),
        parent_topic_id: parent_topic_id.map(str::to_string),
        sheet_id: sheet_id.to_string(),
        sheet_title: sheet_title.to_string(),
        sheet_ordinal,
        kind: node.kind,
        title: node.title.clone(),
        notes_plain: node.notes_plain.clone(),
        labels: node.labels.clone(),
        depth: depth as i32,
        sort_order: sort_order as i32,
        breadcrumb,
        lex_hash,
        embed_text,
        embed_hash,
    });

    ancestor_titles.push(node.title.as_str());
    for (idx, child) in node.children.iter().enumerate() {
        path_chain.push(idx);
        flatten_node(
            file_stem,
            sheet_id,
            sheet_title,
            sheet_ordinal,
            Some(&topic_id),
            child,
            depth + 1,
            idx,
            path_chain,
            ancestor_titles,
            seen_ids,
            limits,
            out,
        )?;
        path_chain.pop();
    }
    ancestor_titles.pop();

    Ok(())
}

fn allocate_unique_id(
    raw_id: &str,
    sheet_ordinal: i32,
    path_chain: &[usize],
    seen_ids: &mut HashSet<String>,
) -> String {
    let trimmed = raw_id.trim();
    if !trimmed.is_empty() && seen_ids.insert(trimmed.to_string()) {
        return trimmed.to_string();
    }

    let chain_str = path_chain
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(".");
    let base = format!("~{sheet_ordinal}.{chain_str}");
    if seen_ids.insert(base.clone()) {
        return base;
    }

    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}#{suffix}");
        if seen_ids.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

pub fn compute_lex_hash(title: &str, notes_plain: &str, labels: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"lex_hash_v1");
    hash_len_prefixed(&mut hasher, title.as_bytes());
    hash_len_prefixed(&mut hasher, notes_plain.as_bytes());
    hasher.update((labels.len() as u64).to_le_bytes());
    for label in labels {
        hash_len_prefixed(&mut hasher, label.as_bytes());
    }
    hex_lower(&hasher.finalize())
}

pub fn build_embed_text_v1(
    file_stem: &str,
    sheet_title: &str,
    ancestor_titles: &[&str],
    title: &str,
    notes_plain: &str,
    labels: &[String],
) -> String {
    let mut path_segments = Vec::with_capacity(3 + ancestor_titles.len());
    path_segments.push(file_stem);
    path_segments.push(sheet_title);
    path_segments.extend(ancestor_titles.iter().copied());
    path_segments.push(title);

    let mut sections = vec![path_segments.join(" › ")];
    if !notes_plain.is_empty() {
        sections.push(notes_plain.to_string());
    }
    if !labels.is_empty() {
        sections.push(labels.join(", "));
    }
    sections.join("\n")
}

pub fn compute_embed_hash(embed_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"embed_text_v1");
    hasher.update(embed_text.as_bytes());
    hex_lower(&hasher.finalize())
}

fn hash_len_prefixed(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
