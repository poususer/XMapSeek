use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use crate::dto::{CopyBranchResult, Id};
use crate::error::{AppError, ErrorCode};
use crate::storage::topics::{list_topics_by_file, TopicRecord};

/// Maximum allowed Markdown payload size for `copy_branch_markdown` (`design.md §3.3`).
pub const MAX_BRANCH_MARKDOWN_BYTES: usize = 4 * 1024 * 1024;

/// Abstraction over clipboard write operations so tests never clobber the OS clipboard.
pub trait ClipboardWriter: Send + Sync {
    fn set_text(&self, text: &str) -> Result<(), AppError>;
}

/// Production clipboard writer backed by `arboard`.
#[derive(Debug, Default)]
pub struct SystemClipboard;

impl ClipboardWriter for SystemClipboard {
    fn set_text(&self, text: &str) -> Result<(), AppError> {
        let mut cb = arboard::Clipboard::new().map_err(|_| {
            AppError::new(
                ErrorCode::ClipboardError,
                "Failed to access system clipboard",
            )
        })?;
        cb.set_text(text.to_string()).map_err(|_| {
            AppError::new(
                ErrorCode::ClipboardError,
                "Failed to write to system clipboard",
            )
        })
    }
}

/// Deterministic in-memory clipboard writer for unit and integration tests.
#[derive(Debug, Default)]
pub struct MemoryClipboard {
    text: Mutex<Option<String>>,
    fail_on_write: AtomicBool,
}

impl MemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_text(&self) -> Option<String> {
        self.text.lock().ok().and_then(|g| g.clone())
    }

    pub fn set_fail_on_write(&self, fail: bool) {
        self.fail_on_write.store(fail, Ordering::SeqCst);
    }
}

impl ClipboardWriter for MemoryClipboard {
    fn set_text(&self, text: &str) -> Result<(), AppError> {
        if self.fail_on_write.load(Ordering::SeqCst) {
            return Err(AppError::new(
                ErrorCode::ClipboardError,
                "Simulated clipboard write failure",
            ));
        }
        let mut guard = self
            .text
            .lock()
            .map_err(|_| AppError::internal("MemoryClipboard lock poisoned"))?;
        *guard = Some(text.to_string());
        Ok(())
    }
}

/// Escapes Markdown syntax characters in untrusted topic titles, labels, or single note lines.
pub fn escape_markdown_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut leading_digits_only = true;

    for ch in raw.chars() {
        if ch == '.' && leading_digits_only && !out.is_empty() {
            out.push_str("\\.");
            leading_digits_only = false;
            continue;
        }
        if !ch.is_ascii_digit() {
            leading_digits_only = false;
        }
        match ch {
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '#' | '+' | '-' | '!'
            | '|' | '>' | '<' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Collapses line breaks to spaces before escaping so topic titles and labels stay single-line.
pub fn escape_markdown_inline(raw: &str) -> String {
    let normalized = raw.replace("\r\n", " ").replace(['\r', '\n'], " ");
    escape_markdown_line(&normalized)
}

fn ensure_visible_online_file(conn: &Connection, file_id: Id) -> Result<(), AppError> {
    let row = conn
        .query_row(
            "SELECT f.excluded, d.enabled, d.state
             FROM files f
             JOIN directories d ON d.id = f.dir_id
             WHERE f.id = ?1",
            params![file_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;

    let Some((excluded, enabled, dir_state)) = row else {
        return Err(AppError::not_found("File not found"));
    };
    if excluded != 0 || enabled == 0 || dir_state == "offline" {
        return Err(AppError::not_found("File is excluded or offline"));
    }
    Ok(())
}

/// Renders the branch rooted at `(file_id, topic_id)` as two-space indented Markdown.
pub fn render_branch_markdown(
    conn: &Connection,
    file_id: Id,
    topic_id: &str,
) -> Result<(String, u64), AppError> {
    ensure_visible_online_file(conn, file_id)?;
    let topics = list_topics_by_file(conn, file_id)?;

    let by_id: HashMap<&str, &TopicRecord> =
        topics.iter().map(|t| (t.topic_id.as_str(), t)).collect();
    let root = by_id
        .get(topic_id)
        .copied()
        .ok_or_else(|| AppError::not_found("Topic not found"))?;

    let mut children_map: HashMap<Option<&str>, Vec<&TopicRecord>> = HashMap::new();
    for t in &topics {
        if t.sheet_id == root.sheet_id {
            children_map
                .entry(t.parent_topic_id.as_deref())
                .or_default()
                .push(t);
        }
    }
    for children in children_map.values_mut() {
        children.sort_by_key(|t| (t.sort_order, t.id));
    }

    let mut lines: Vec<String> = Vec::new();
    let mut visited: HashSet<&str> = HashSet::new();
    let mut node_count = 0u64;

    render_branch_dfs(
        root,
        0,
        &children_map,
        &mut visited,
        &mut lines,
        &mut node_count,
    );

    let markdown = lines.join("\n");
    if markdown.len() > MAX_BRANCH_MARKDOWN_BYTES {
        return Err(AppError::new(
            ErrorCode::ClipboardError,
            "Branch markdown exceeds 4 MiB limit",
        ));
    }
    Ok((markdown, node_count))
}

fn render_branch_dfs<'a>(
    node: &'a TopicRecord,
    depth: usize,
    children_map: &HashMap<Option<&'a str>, Vec<&'a TopicRecord>>,
    visited: &mut HashSet<&'a str>,
    lines: &mut Vec<String>,
    node_count: &mut u64,
) {
    if !visited.insert(node.topic_id.as_str()) {
        return;
    }
    *node_count += 1;

    let indent = "  ".repeat(depth);
    lines.push(format!("{indent}- {}", escape_markdown_inline(&node.title)));

    let labels: Vec<String> = serde_json::from_str(&node.labels_json).unwrap_or_default();
    if !labels.is_empty() {
        let escaped_labels: Vec<String> =
            labels.iter().map(|l| escape_markdown_inline(l)).collect();
        lines.push(format!("{indent}  [{}]", escaped_labels.join(", ")));
    }

    if !node.notes_plain.trim().is_empty() {
        for note_line in node.notes_plain.lines() {
            let trimmed = note_line.trim_end_matches('\r');
            if !trimmed.trim().is_empty() {
                lines.push(format!("{indent}  {}", escape_markdown_line(trimmed)));
            }
        }
    }

    if let Some(children) = children_map.get(&Some(node.topic_id.as_str())) {
        for &child in children {
            render_branch_dfs(child, depth + 1, children_map, visited, lines, node_count);
        }
    }
}

/// Renders branch Markdown and writes it to the clipboard as plain text.
pub fn copy_branch_markdown_with_writer(
    conn: &Connection,
    clipboard: &dyn ClipboardWriter,
    file_id: Id,
    topic_id: &str,
) -> Result<CopyBranchResult, AppError> {
    let (markdown, node_count) = render_branch_markdown(conn, file_id, topic_id)?;
    let bytes = markdown.len() as u64;
    clipboard.set_text(&markdown)?;
    Ok(CopyBranchResult { node_count, bytes })
}
