use rusqlite::types::Value as SqlValue;

use crate::dto::{Id, PathFilter};

pub const SNIPPET_MAX_CHARS: usize = 160;

pub struct ScopeSql {
    pub where_clause: String,
    pub params: Vec<SqlValue>,
}

/// Builds the canonical scope SQL filter (`d.enabled = 1 AND f.excluded = 0 AND f.status != 'failed'`)
/// plus optional `file_id` and `path_filters` predicates.
pub fn build_scope_sql(path_filters: Option<&[PathFilter]>, file_id: Option<Id>) -> ScopeSql {
    let mut clauses = Vec::with_capacity(5);
    clauses.push("d.enabled = 1".to_string());
    clauses.push("f.excluded = 0".to_string());
    clauses.push("f.status != 'failed'".to_string());
    let mut params: Vec<SqlValue> = Vec::new();

    if let Some(fid) = file_id {
        clauses.push("f.id = ?".to_string());
        params.push(SqlValue::Integer(fid));
    }

    if let Some(filters) = path_filters {
        if !filters.is_empty() {
            let mut or_parts = Vec::with_capacity(filters.len());
            for pf in filters {
                if let Some(ref subdir) = pf.subdir {
                    or_parts.push("(f.dir_id = ? AND f.subdir = ?)".to_string());
                    params.push(SqlValue::Integer(pf.dir_id));
                    params.push(SqlValue::Text(subdir.to_lowercase()));
                } else {
                    or_parts.push("f.dir_id = ?".to_string());
                    params.push(SqlValue::Integer(pf.dir_id));
                }
            }
            clauses.push(format!("({})", or_parts.join(" OR ")));
        }
    }

    ScopeSql {
        where_clause: clauses.join(" AND "),
        params,
    }
}

pub fn build_snippet(notes_plain: &str) -> String {
    if notes_plain.is_empty() {
        return String::new();
    }
    let mut chars = notes_plain.chars();
    let truncated: String = chars.by_ref().take(SNIPPET_MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

pub fn parse_labels_json(labels_json: &str) -> Vec<String> {
    if labels_json.is_empty() || labels_json == "[]" {
        return Vec::new();
    }
    serde_json::from_str(labels_json).unwrap_or_default()
}

pub fn split_breadcrumb(breadcrumb: &str) -> Vec<String> {
    if breadcrumb.is_empty() {
        Vec::new()
    } else {
        breadcrumb.split('\x1F').map(str::to_string).collect()
    }
}
