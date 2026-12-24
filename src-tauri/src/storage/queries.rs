use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{Crumb, Id, LocalTree, Outline, OutlineNode, OutlineSheet, TopicKind, TreeNode};
use crate::error::AppError;
use crate::storage::files::require_visible_online_file;
use crate::storage::topics::{list_topics_by_file, TopicRecord};

fn parse_topic_kind(raw: &str) -> TopicKind {
    match raw {
        "root" => TopicKind::Root,
        "detached" => TopicKind::Detached,
        _ => TopicKind::Attached,
    }
}

fn parse_labels(labels_json: &str) -> Vec<String> {
    if labels_json == "[]" || labels_json.is_empty() {
        return Vec::new();
    }
    serde_json::from_str(labels_json).unwrap_or_default()
}

struct LocalTopicRow {
    topic_id: String,
    parent_topic_id: Option<String>,
    sheet_id: String,
    sheet_title: String,
    kind: String,
    title: String,
    notes_plain: String,
    labels_json: String,
    depth: i32,
    sort_order: i32,
    has_children: bool,
}

fn map_local_topic_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalTopicRow> {
    Ok(LocalTopicRow {
        topic_id: row.get(0)?,
        parent_topic_id: row.get(1)?,
        sheet_id: row.get(2)?,
        sheet_title: row.get(3)?,
        kind: row.get(4)?,
        title: row.get(5)?,
        notes_plain: row.get(6)?,
        labels_json: row.get(7)?,
        depth: row.get(8)?,
        sort_order: row.get(9)?,
        has_children: row.get::<_, i64>(10)? != 0,
    })
}

fn local_row_to_tree_node(row: LocalTopicRow) -> TreeNode {
    TreeNode {
        topic_id: row.topic_id,
        parent_topic_id: row.parent_topic_id,
        title: row.title,
        notes: row.notes_plain,
        labels: parse_labels(&row.labels_json),
        depth: row.depth.max(0) as u32,
        has_children: row.has_children,
        ordinal: row.sort_order.max(0) as u32,
        kind: parse_topic_kind(&row.kind),
    }
}

fn fetch_topic_by_id(
    conn: &Connection,
    file_id: Id,
    topic_id: &str,
) -> Result<Option<LocalTopicRow>, AppError> {
    let mut stmt = conn.prepare_cached(
        "SELECT t.topic_id, t.parent_topic_id, t.sheet_id, t.sheet_title,
                t.kind, t.title, t.notes_plain, t.labels_json, t.depth, t.sort_order,
                EXISTS(SELECT 1 FROM topics c WHERE c.file_id = t.file_id AND c.parent_topic_id = t.topic_id)
         FROM topics t
         WHERE t.file_id = ?1 AND t.topic_id = ?2",
    )?;
    stmt.query_row(params![file_id, topic_id], map_local_topic_row)
        .optional()
        .map_err(AppError::from)
}

/// Queries the local tree around `(file_id, topic_id)` using indexed point/range lookups
/// (`O(depth + children + sibling_limit)` instead of loading the full file).
pub fn get_local_tree(
    conn: &Connection,
    file_id: Id,
    topic_id: &str,
    sibling_limit: Option<u32>,
) -> Result<LocalTree, AppError> {
    let file_meta = require_visible_online_file(conn, file_id)?;

    let focus = fetch_topic_by_id(conn, file_meta.id, topic_id)?
        .ok_or_else(|| AppError::not_found("Topic not found"))?;

    // Walk ancestor chain via UNIQUE(file_id, topic_id) index (bounded by depth + cycle set).
    let mut chain: Vec<Crumb> = vec![Crumb {
        topic_id: Some(focus.topic_id.clone()),
        title: focus.title.clone(),
    }];
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(focus.topic_id.clone());

    let mut parent_node: Option<TreeNode> = None;
    let mut cursor_parent_id = focus.parent_topic_id.clone();

    if let Some(ref pid) = cursor_parent_id {
        if let Some(mut p_row) = fetch_topic_by_id(conn, file_meta.id, pid)? {
            p_row.has_children = true;
            if visited.insert(p_row.topic_id.clone()) {
                chain.push(Crumb {
                    topic_id: Some(p_row.topic_id.clone()),
                    title: p_row.title.clone(),
                });
                cursor_parent_id = p_row.parent_topic_id.clone();
            } else {
                cursor_parent_id = None;
            }
            parent_node = Some(local_row_to_tree_node(p_row));
        } else {
            cursor_parent_id = None;
        }
    }

    if cursor_parent_id.is_some() {
        let mut anc_stmt = conn.prepare_cached(
            "SELECT topic_id, parent_topic_id, title
             FROM topics
             WHERE file_id = ?1 AND topic_id = ?2",
        )?;
        while let Some(pid) = cursor_parent_id {
            let next: Option<(String, Option<String>, String)> = anc_stmt
                .query_row(params![file_meta.id, pid], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .optional()?;
            let Some((tid, next_pid, title)) = next else {
                break;
            };
            if !visited.insert(tid.clone()) {
                break;
            }
            chain.push(Crumb {
                topic_id: Some(tid),
                title,
            });
            cursor_parent_id = next_pid;
        }
    }

    chain.reverse();
    let mut path = Vec::with_capacity(chain.len() + 1);
    path.push(Crumb {
        topic_id: None,
        title: focus.sheet_title.clone(),
    });
    path.extend(chain);

    // Fetch siblings using `idx_topics_file_parent`.
    let limit_i64 = sibling_limit.map(|l| l as i64).unwrap_or(-1);
    let siblings_vec = if let Some(ref pid) = focus.parent_topic_id {
        let mut stmt = conn.prepare_cached(
            "SELECT t.topic_id, t.parent_topic_id, t.sheet_id, t.sheet_title,
                    t.kind, t.title, t.notes_plain, t.labels_json, t.depth, t.sort_order,
                    EXISTS(SELECT 1 FROM topics c WHERE c.file_id = t.file_id AND c.parent_topic_id = t.topic_id)
             FROM topics t
             WHERE t.file_id = ?1 AND t.parent_topic_id = ?2 AND t.sheet_id = ?3 AND t.topic_id != ?4
             ORDER BY t.sort_order ASC, t.id ASC
             LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![file_meta.id, pid, focus.sheet_id, focus.topic_id, limit_i64],
            map_local_topic_row,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(local_row_to_tree_node(row?));
        }
        out
    } else {
        let mut stmt = conn.prepare_cached(
            "SELECT t.topic_id, t.parent_topic_id, t.sheet_id, t.sheet_title,
                    t.kind, t.title, t.notes_plain, t.labels_json, t.depth, t.sort_order,
                    EXISTS(SELECT 1 FROM topics c WHERE c.file_id = t.file_id AND c.parent_topic_id = t.topic_id)
             FROM topics t
             WHERE t.file_id = ?1 AND t.parent_topic_id IS NULL AND t.sheet_id = ?2 AND t.topic_id != ?3
             ORDER BY t.sort_order ASC, t.id ASC
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(
            params![file_meta.id, focus.sheet_id, focus.topic_id, limit_i64],
            map_local_topic_row,
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(local_row_to_tree_node(row?));
        }
        out
    };

    // Fetch direct children using `idx_topics_file_parent`.
    let mut child_stmt = conn.prepare_cached(
        "SELECT t.topic_id, t.parent_topic_id, t.sheet_id, t.sheet_title,
                t.kind, t.title, t.notes_plain, t.labels_json, t.depth, t.sort_order,
                EXISTS(SELECT 1 FROM topics c WHERE c.file_id = t.file_id AND c.parent_topic_id = t.topic_id)
         FROM topics t
         WHERE t.file_id = ?1 AND t.parent_topic_id = ?2
         ORDER BY t.sort_order ASC, t.id ASC",
    )?;
    let child_rows =
        child_stmt.query_map(params![file_meta.id, focus.topic_id], map_local_topic_row)?;
    let mut children_vec = Vec::new();
    for row in child_rows {
        children_vec.push(local_row_to_tree_node(row?));
    }

    let focus_node = local_row_to_tree_node(focus);

    Ok(LocalTree {
        path,
        parent: parent_node,
        focus: focus_node,
        siblings: siblings_vec,
        children: children_vec,
        file_rev: file_meta.rev,
    })
}

/// Queries the full read-only outline of `file_id` across all sheets in pre-order (`W2-B08`).
/// Returns `NOT_FOUND` if the file is missing, excluded, disabled, or its directory is offline.
pub fn get_outline(conn: &Connection, file_id: Id) -> Result<Outline, AppError> {
    let file_meta = require_visible_online_file(conn, file_id)?;
    let topics = list_topics_by_file(conn, file_meta.id)?;

    let mut sheets: Vec<OutlineSheet> = Vec::new();
    let mut seen_sheets: HashSet<&str> = HashSet::new();
    let mut sheet_topics: HashMap<&str, Vec<&TopicRecord>> = HashMap::new();

    for t in &topics {
        if seen_sheets.insert(t.sheet_id.as_str()) {
            sheets.push(OutlineSheet {
                sheet_id: t.sheet_id.clone(),
                title: t.sheet_title.clone(),
            });
        }
        sheet_topics.entry(t.sheet_id.as_str()).or_default().push(t);
    }

    let mut nodes: Vec<OutlineNode> = Vec::with_capacity(topics.len());
    for sheet in &sheets {
        let Some(list) = sheet_topics.get(sheet.sheet_id.as_str()) else {
            continue;
        };

        let mut children_map: HashMap<Option<&str>, Vec<&TopicRecord>> =
            HashMap::with_capacity(list.len());
        for &t in list {
            children_map
                .entry(t.parent_topic_id.as_deref())
                .or_default()
                .push(t);
        }
        // `list_topics_by_file` is already ordered by (sheet_ordinal, sort_order, id).
        let mut visited: HashSet<&str> = HashSet::with_capacity(list.len());
        if let Some(roots) = children_map.get(&None) {
            for &root in roots {
                dfs_outline(root, &children_map, &mut visited, &mut nodes);
            }
        }
    }

    Ok(Outline {
        file_id: file_meta.id,
        file_rev: file_meta.rev,
        sheets,
        nodes,
    })
}

fn dfs_outline<'a>(
    node: &'a TopicRecord,
    children_map: &HashMap<Option<&'a str>, Vec<&'a TopicRecord>>,
    visited: &mut HashSet<&'a str>,
    out: &mut Vec<OutlineNode>,
) {
    if !visited.insert(node.topic_id.as_str()) {
        return;
    }
    out.push(OutlineNode {
        topic_id: node.topic_id.clone(),
        parent_topic_id: node.parent_topic_id.clone(),
        sheet_id: node.sheet_id.clone(),
        depth: node.depth.max(0) as u32,
        title: node.title.clone(),
        notes: node.notes_plain.clone(),
        labels: parse_labels(&node.labels_json),
    });

    if let Some(children) = children_map.get(&Some(node.topic_id.as_str())) {
        for &child in children {
            dfs_outline(child, children_map, visited, out);
        }
    }
}
