use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection};

use crate::dto::{Id, TopicKind};
use crate::error::AppError;
use crate::parser::flatten::FlattenedTopic;
use crate::search::lexical::encode::build_topic_lex_and_fts;
use crate::storage::embeddings::upsert_embedding_if_fresh;
use crate::storage::exclusions::is_segment_match;
use crate::storage::files::{upsert_file, FileRecord, UpsertFileInput};
use crate::storage::fts::{sync_lex_and_fts_new_tx, sync_lex_and_fts_tx};
use crate::storage::lex::TopicLexRecord;
use crate::storage::topics::{
    delete_topics_tx, insert_topic, list_topics_by_file, update_topic_content,
    update_topic_structure, NewTopic, TopicRecord, TopicStructureUpdate,
};
use crate::storage::Storage;

#[derive(Debug, Clone)]
pub struct FileMetaInput {
    pub dir_id: Id,
    pub rel_path: String,
    pub rel_key: String,
    pub subdir: String,
    pub file_name: String,
    pub file_stem: String,
    pub file_size: i64,
    pub mtime_ms: i64,
    pub file_hash: Option<String>,
    pub format: String,
    pub parser_version: i32,
    pub sheet_count: i64,
}

#[derive(Debug, Clone)]
pub struct DiffOutcome {
    pub file: FileRecord,
    pub is_new_file: bool,
    pub inserted_topic_ids: Vec<String>,
    pub deleted_topic_ids: Vec<String>,
    pub lex_rewritten_topic_ids: Vec<String>,
    pub embed_changed_topic_ids: Vec<String>,
    pub reparented_topic_ids: Vec<String>,
    pub structure_only_topic_ids: Vec<String>,
}

/// Optional off-lock precomputed lex + FTS5 payloads for a file's flattened topics.
pub struct PrecomputedTopicLex {
    pub lex: TopicLexRecord,
    pub fts_terms: String,
}

pub fn precompute_topics_lex(topics: &[FlattenedTopic]) -> Vec<PrecomputedTopicLex> {
    topics
        .iter()
        .map(|t| {
            let (lex, fts_terms) = build_topic_lex_and_fts(0, &t.title, &t.notes_plain, &t.labels);
            PrecomputedTopicLex { lex, fts_terms }
        })
        .collect()
}

pub fn topic_kind_to_str(kind: TopicKind) -> &'static str {
    match kind {
        TopicKind::Root => "root",
        TopicKind::Attached => "attached",
        TopicKind::Detached => "detached",
    }
}

pub fn str_to_topic_kind(raw: &str) -> TopicKind {
    match raw {
        "root" => TopicKind::Root,
        "detached" => TopicKind::Detached,
        _ => TopicKind::Attached,
    }
}

fn is_file_excluded_by_rules(
    conn: &Connection,
    dir_id: Id,
    rel_key: &str,
) -> Result<bool, AppError> {
    let mut stmt = conn.prepare_cached("SELECT kind, rel_key FROM exclusions WHERE dir_id = ?1")?;
    let rows = stmt.query_map(params![dir_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (kind, ex_key) = row?;
        if kind == "file" {
            if rel_key == ex_key {
                return Ok(true);
            }
        } else if is_segment_match(&ex_key, rel_key) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Applies a single-file incremental node diff inside one SQLite transaction.
pub fn apply_file_diff(
    storage: &Storage,
    meta: &FileMetaInput,
    topics: &[FlattenedTopic],
) -> Result<DiffOutcome, AppError> {
    storage.write(|conn| apply_file_diff_tx(conn, meta, topics))
}

pub fn apply_file_diff_tx(
    conn: &mut Connection,
    meta: &FileMetaInput,
    topics: &[FlattenedTopic],
) -> Result<DiffOutcome, AppError> {
    let tx = conn.transaction()?;
    let outcome = apply_file_diff_in_tx(&tx, meta, topics, None)?;
    tx.commit()?;
    Ok(outcome)
}

/// Applies a file diff within an existing caller-managed transaction (enables multi-file batch commits).
pub fn apply_file_diff_in_tx(
    tx: &Connection,
    meta: &FileMetaInput,
    topics: &[FlattenedTopic],
    precomputed: Option<&[PrecomputedTopicLex]>,
) -> Result<DiffOutcome, AppError> {
    let existing_file_id: Option<i64> = tx
        .prepare_cached("SELECT id FROM files WHERE dir_id = ?1 AND rel_key = ?2")?
        .query_row(params![meta.dir_id, meta.rel_key], |r| r.get(0))
        .ok();
    let is_new_file = existing_file_id.is_none();

    let excluded = is_file_excluded_by_rules(tx, meta.dir_id, &meta.rel_key)?;
    let file = upsert_file(
        tx,
        &UpsertFileInput {
            dir_id: meta.dir_id,
            rel_path: meta.rel_path.clone(),
            rel_key: meta.rel_key.clone(),
            subdir: meta.subdir.clone(),
            file_name: meta.file_name.clone(),
            file_stem: meta.file_stem.clone(),
            file_size: meta.file_size,
            mtime_ms: meta.mtime_ms,
            file_hash: meta.file_hash.clone(),
            format: meta.format.clone(),
            parser_version: meta.parser_version,
            sheet_count: meta.sheet_count,
            topic_count: topics.len() as i64,
            status: "ok".to_string(),
            last_error: None,
            excluded,
        },
    )?;

    let old_by_id: HashMap<String, TopicRecord> = if is_new_file {
        HashMap::new()
    } else {
        list_topics_by_file(tx, file.id)?
            .into_iter()
            .map(|t| (t.topic_id.clone(), t))
            .collect()
    };

    let mut deleted_topic_ids = Vec::new();
    if !old_by_id.is_empty() {
        let new_ids: HashSet<&str> = topics.iter().map(|t| t.topic_id.as_str()).collect();
        let mut deleted_pks = Vec::new();
        for (tid, old) in &old_by_id {
            if !new_ids.contains(tid.as_str()) {
                deleted_pks.push(old.id);
                deleted_topic_ids.push(tid.clone());
            }
        }
        if !deleted_pks.is_empty() {
            delete_topics_tx(tx, &deleted_pks)?;
        }
    }

    // Track subtrees whose `parent_topic_id` changed so same-named parent moves
    // cannot reuse stale cached vectors from the previous parent.
    let mut reparented_set: HashSet<&str> = HashSet::new();
    if !old_by_id.is_empty() {
        for new in topics {
            let parent_reparented = new
                .parent_topic_id
                .as_deref()
                .is_some_and(|pid| reparented_set.contains(pid));
            let self_reparented = old_by_id
                .get(&new.topic_id)
                .is_some_and(|old| old.parent_topic_id != new.parent_topic_id);
            if parent_reparented || self_reparented {
                reparented_set.insert(new.topic_id.as_str());
            }
        }
    }

    let mut inserted_topic_ids = Vec::new();
    let mut lex_rewritten_topic_ids = Vec::new();
    let mut embed_changed_topic_ids = Vec::new();
    let mut reparented_topic_ids = Vec::new();
    let mut structure_only_topic_ids = Vec::new();
    let mut del_emb_stmt = tx.prepare_cached("DELETE FROM embeddings WHERE topic_pk = ?1")?;

    for (idx, new) in topics.iter().enumerate() {
        let labels_json = if new.labels.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&new.labels)?
        };
        let kind_str = topic_kind_to_str(new.kind);
        let new_topic = NewTopic {
            file_id: file.id,
            topic_id: new.topic_id.clone(),
            parent_topic_id: new.parent_topic_id.clone(),
            sheet_id: new.sheet_id.clone(),
            sheet_title: new.sheet_title.clone(),
            sheet_ordinal: new.sheet_ordinal,
            kind: kind_str.to_string(),
            title: new.title.clone(),
            notes_plain: new.notes_plain.clone(),
            labels_json,
            depth: new.depth,
            sort_order: new.sort_order,
            breadcrumb: new.breadcrumb.clone(),
            lex_hash: new.lex_hash.clone(),
            embed_hash: new.embed_hash.clone(),
        };

        match old_by_id.get(&new.topic_id) {
            None => {
                let pk = insert_topic(tx, &new_topic)?;
                if let Some(pre) = precomputed.and_then(|slice| slice.get(idx)) {
                    let mut lex_rec = pre.lex.clone();
                    lex_rec.topic_pk = pk;
                    sync_lex_and_fts_new_tx(tx, &lex_rec, &pre.fts_terms)?;
                } else {
                    let (lex_rec, fts_terms) =
                        build_topic_lex_and_fts(pk, &new.title, &new.notes_plain, &new.labels);
                    sync_lex_and_fts_new_tx(tx, &lex_rec, &fts_terms)?;
                }
                inserted_topic_ids.push(new.topic_id.clone());
                lex_rewritten_topic_ids.push(new.topic_id.clone());
                embed_changed_topic_ids.push(new.topic_id.clone());
            }
            Some(old) => {
                let lex_changed = old.lex_hash != new.lex_hash;
                let embed_changed = old.embed_hash != new.embed_hash;
                let is_reparented = reparented_set.contains(new.topic_id.as_str());
                let structure_changed = old.parent_topic_id != new.parent_topic_id
                    || old.sheet_id != new.sheet_id
                    || old.sheet_title != new.sheet_title
                    || old.sheet_ordinal != new.sheet_ordinal
                    || old.kind != kind_str
                    || old.depth != new.depth
                    || old.sort_order != new.sort_order
                    || old.breadcrumb != new.breadcrumb;

                if lex_changed || embed_changed {
                    update_topic_content(tx, old.id, &new_topic)?;
                    if lex_changed {
                        if let Some(pre) = precomputed.and_then(|slice| slice.get(idx)) {
                            let mut lex_rec = pre.lex.clone();
                            lex_rec.topic_pk = old.id;
                            sync_lex_and_fts_tx(tx, &lex_rec, &pre.fts_terms)?;
                        } else {
                            let (lex_rec, fts_terms) = build_topic_lex_and_fts(
                                old.id,
                                &new.title,
                                &new.notes_plain,
                                &new.labels,
                            );
                            sync_lex_and_fts_tx(tx, &lex_rec, &fts_terms)?;
                        }
                        lex_rewritten_topic_ids.push(new.topic_id.clone());
                    }
                    if embed_changed {
                        embed_changed_topic_ids.push(new.topic_id.clone());
                    }
                } else if structure_changed {
                    update_topic_structure(
                        tx,
                        &TopicStructureUpdate {
                            topic_pk: old.id,
                            parent_topic_id: new.parent_topic_id.as_deref(),
                            sheet_id: &new.sheet_id,
                            sheet_title: &new.sheet_title,
                            sheet_ordinal: new.sheet_ordinal,
                            depth: new.depth,
                            sort_order: new.sort_order,
                            breadcrumb: &new.breadcrumb,
                        },
                    )?;
                    structure_only_topic_ids.push(new.topic_id.clone());
                }

                if is_reparented {
                    del_emb_stmt.execute(params![old.id])?;
                    reparented_topic_ids.push(new.topic_id.clone());
                }
            }
        }
    }

    Ok(DiffOutcome {
        file,
        is_new_file,
        inserted_topic_ids,
        deleted_topic_ids,
        lex_rewritten_topic_ids,
        embed_changed_topic_ids,
        reparented_topic_ids,
        structure_only_topic_ids,
    })
}

/// Reserved write-back verification hook for Wave 3 vector worker (`design.md §2.3`).
pub fn commit_embedding_if_fresh(
    storage: &Storage,
    topic_pk: i64,
    model_id: &str,
    embed_hash: &str,
    vec: &[f32],
) -> Result<bool, AppError> {
    storage.write(|conn| upsert_embedding_if_fresh(conn, topic_pk, model_id, embed_hash, vec))
}
