use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{Crumb, Id, LocalTree, Outline, OutlineNode, OutlineSheet, TopicKind, TreeNode};
use crate::error::AppError;
use crate::storage::topics::{list_topics_by_file, TopicRecord};

struct VisibleFileMeta {
    id: Id,
    rev: i64,
}

fn require_visible_online_file(
    conn: &Connection,
    file_id: Id,
) -> Result<VisibleFileMeta, AppError> {
    let row = conn
        .query_row(
            "SELECT f.id, f.rev, f.excluded, d.enabled, d.state
             FROM files f
             JOIN directories d ON d.id = f.dir_id
             WHERE f.id = ?1",
            params![file_id],
            |r| {
                Ok((
                    r.get::<_, Id>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;

    let Some((id, rev, excluded, enabled, dir_state)) = row else {
        return Err(AppError::not_found("File not found"));
    };

    if excluded != 0 || enabled == 0 || dir_state == "offline" {
        return Err(AppError::not_found("File is excluded or offline"));
    }

    Ok(VisibleFileMeta { id, rev })
}

fn parse_topic_kind(raw: &str) -> TopicKind {
    match raw {
        "root" => TopicKind::Root,
        "detached" => TopicKind::Detached,
        _ => TopicKind::Attached,
    }
}

fn parse_labels(labels_json: &str) -> Vec<String> {
    serde_json::from_str(labels_json).unwrap_or_default()
}

fn to_tree_node(topic: &TopicRecord, has_children: bool) -> TreeNode {
    TreeNode {
        topic_id: topic.topic_id.clone(),
        parent_topic_id: topic.parent_topic_id.clone(),
        title: topic.title.clone(),
        notes: topic.notes_plain.clone(),
        labels: parse_labels(&topic.labels_json),
        depth: topic.depth.max(0) as u32,
        has_children,
        ordinal: topic.sort_order.max(0) as u32,
        kind: parse_topic_kind(&topic.kind),
    }
}

/// Queries the local tree around `(file_id, topic_id)` (`W2-B08`).
/// Returns `NOT_FOUND` if the file is missing, excluded, disabled, or its directory is offline.
pub fn get_local_tree(
    conn: &Connection,
    file_id: Id,
    topic_id: &str,
    sibling_limit: Option<u32>,
) -> Result<LocalTree, AppError> {
    let file_meta = require_visible_online_file(conn, file_id)?;
    let topics = list_topics_by_file(conn, file_meta.id)?;

    let by_id: HashMap<&str, &TopicRecord> =
        topics.iter().map(|t| (t.topic_id.as_str(), t)).collect();
    let focus = by_id
        .get(topic_id)
        .copied()
        .ok_or_else(|| AppError::not_found("Topic not found"))?;

    let mut parent_has_children: HashSet<&str> = HashSet::new();
    for t in &topics {
        if let Some(ref pid) = t.parent_topic_id {
            parent_has_children.insert(pid.as_str());
        }
    }

    let mut chain: Vec<Crumb> = Vec::new();
    let mut visited: HashSet<&str> = HashSet::new();
    let mut cursor: Option<&TopicRecord> = Some(focus);
    while let Some(node) = cursor {
        if !visited.insert(node.topic_id.as_str()) {
            break;
        }
        chain.push(Crumb {
            topic_id: Some(node.topic_id.clone()),
            title: node.title.clone(),
        });
        cursor = node
            .parent_topic_id
            .as_deref()
            .and_then(|pid| by_id.get(pid).copied());
    }
    chain.reverse();

    let mut path = Vec::with_capacity(chain.len() + 1);
    path.push(Crumb {
        topic_id: None,
        title: focus.sheet_title.clone(),
    });
    path.extend(chain);

    let parent = focus
        .parent_topic_id
        .as_deref()
        .and_then(|pid| by_id.get(pid).copied())
        .map(|p| to_tree_node(p, true));

    let focus_node = to_tree_node(focus, parent_has_children.contains(focus.topic_id.as_str()));

    let mut siblings_vec: Vec<TreeNode> = topics
        .iter()
        .filter(|t| {
            t.sheet_id == focus.sheet_id
                && t.parent_topic_id == focus.parent_topic_id
                && t.topic_id != focus.topic_id
        })
        .map(|t| to_tree_node(t, parent_has_children.contains(t.topic_id.as_str())))
        .collect();
    siblings_vec.sort_by_key(|n| n.ordinal);
    if let Some(limit) = sibling_limit {
        siblings_vec.truncate(limit as usize);
    }

    let mut children_vec: Vec<TreeNode> = topics
        .iter()
        .filter(|t| t.parent_topic_id.as_deref() == Some(focus.topic_id.as_str()))
        .map(|t| to_tree_node(t, parent_has_children.contains(t.topic_id.as_str())))
        .collect();
    children_vec.sort_by_key(|n| n.ordinal);

    Ok(LocalTree {
        path,
        parent,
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
    let mut seen_sheets: HashSet<String> = HashSet::new();
    let mut sheet_topics: HashMap<String, Vec<&TopicRecord>> = HashMap::new();

    for t in &topics {
        if seen_sheets.insert(t.sheet_id.clone()) {
            sheets.push(OutlineSheet {
                sheet_id: t.sheet_id.clone(),
                title: t.sheet_title.clone(),
            });
        }
        sheet_topics.entry(t.sheet_id.clone()).or_default().push(t);
    }

    let mut nodes: Vec<OutlineNode> = Vec::with_capacity(topics.len());
    for sheet in &sheets {
        let Some(list) = sheet_topics.get(&sheet.sheet_id) else {
            continue;
        };

        let mut children_map: HashMap<Option<&str>, Vec<&TopicRecord>> = HashMap::new();
        for &t in list {
            children_map
                .entry(t.parent_topic_id.as_deref())
                .or_default()
                .push(t);
        }
        for children in children_map.values_mut() {
            children.sort_by_key(|t| (t.sort_order, t.id));
        }

        let mut visited: HashSet<&str> = HashSet::new();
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
