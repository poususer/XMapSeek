use rusqlite::{params, Connection};

use crate::dto::Id;
use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicRecord {
    pub id: i64,
    pub file_id: Id,
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub sheet_id: String,
    pub sheet_title: String,
    pub sheet_ordinal: i32,
    pub kind: String,
    pub title: String,
    pub notes_plain: String,
    pub labels_json: String,
    pub depth: i32,
    pub sort_order: i32,
    pub breadcrumb: String,
    pub lex_hash: String,
    pub embed_hash: String,
}

#[derive(Debug, Clone)]
pub struct NewTopic {
    pub file_id: Id,
    pub topic_id: String,
    pub parent_topic_id: Option<String>,
    pub sheet_id: String,
    pub sheet_title: String,
    pub sheet_ordinal: i32,
    pub kind: String,
    pub title: String,
    pub notes_plain: String,
    pub labels_json: String,
    pub depth: i32,
    pub sort_order: i32,
    pub breadcrumb: String,
    pub lex_hash: String,
    pub embed_hash: String,
}

pub fn insert_topic(conn: &Connection, topic: &NewTopic) -> Result<i64, AppError> {
    conn.execute(
        "INSERT INTO topics(
            file_id, topic_id, parent_topic_id, sheet_id, sheet_title,
            sheet_ordinal, kind, title, notes_plain, labels_json,
            depth, sort_order, breadcrumb, lex_hash, embed_hash
         ) VALUES(
            ?1, ?2, ?3, ?4, ?5,
            ?6, ?7, ?8, ?9, ?10,
            ?11, ?12, ?13, ?14, ?15
         )",
        params![
            topic.file_id,
            topic.topic_id,
            topic.parent_topic_id,
            topic.sheet_id,
            topic.sheet_title,
            topic.sheet_ordinal,
            topic.kind,
            topic.title,
            topic.notes_plain,
            topic.labels_json,
            topic.depth,
            topic.sort_order,
            topic.breadcrumb,
            topic.lex_hash,
            topic.embed_hash,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub struct TopicStructureUpdate<'a> {
    pub topic_pk: i64,
    pub parent_topic_id: Option<&'a str>,
    pub sheet_id: &'a str,
    pub sheet_title: &'a str,
    pub sheet_ordinal: i32,
    pub depth: i32,
    pub sort_order: i32,
    pub breadcrumb: &'a str,
}

pub fn update_topic_structure(
    conn: &Connection,
    update: &TopicStructureUpdate<'_>,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE topics
         SET parent_topic_id = ?2, sheet_id = ?3, sheet_title = ?4, sheet_ordinal = ?5,
             depth = ?6, sort_order = ?7, breadcrumb = ?8
         WHERE id = ?1",
        params![
            update.topic_pk,
            update.parent_topic_id,
            update.sheet_id,
            update.sheet_title,
            update.sheet_ordinal,
            update.depth,
            update.sort_order,
            update.breadcrumb,
        ],
    )?;
    Ok(())
}

pub fn update_topic_content(
    conn: &Connection,
    topic_pk: i64,
    topic: &NewTopic,
) -> Result<(), AppError> {
    conn.execute(
        "UPDATE topics
         SET parent_topic_id = ?2, sheet_id = ?3, sheet_title = ?4, sheet_ordinal = ?5,
             kind = ?6, title = ?7, notes_plain = ?8, labels_json = ?9,
             depth = ?10, sort_order = ?11, breadcrumb = ?12,
             lex_hash = ?13, embed_hash = ?14
         WHERE id = ?1",
        params![
            topic_pk,
            topic.parent_topic_id,
            topic.sheet_id,
            topic.sheet_title,
            topic.sheet_ordinal,
            topic.kind,
            topic.title,
            topic.notes_plain,
            topic.labels_json,
            topic.depth,
            topic.sort_order,
            topic.breadcrumb,
            topic.lex_hash,
            topic.embed_hash,
        ],
    )?;
    Ok(())
}

pub fn list_topics_by_file(conn: &Connection, file_id: Id) -> Result<Vec<TopicRecord>, AppError> {
    let mut stmt = conn.prepare(
        "SELECT id, file_id, topic_id, parent_topic_id, sheet_id, sheet_title,
                sheet_ordinal, kind, title, notes_plain, labels_json,
                depth, sort_order, breadcrumb, lex_hash, embed_hash
         FROM topics
         WHERE file_id = ?1
         ORDER BY sheet_ordinal ASC, sort_order ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![file_id], |row| {
        Ok(TopicRecord {
            id: row.get(0)?,
            file_id: row.get(1)?,
            topic_id: row.get(2)?,
            parent_topic_id: row.get(3)?,
            sheet_id: row.get(4)?,
            sheet_title: row.get(5)?,
            sheet_ordinal: row.get(6)?,
            kind: row.get(7)?,
            title: row.get(8)?,
            notes_plain: row.get(9)?,
            labels_json: row.get(10)?,
            depth: row.get(11)?,
            sort_order: row.get(12)?,
            breadcrumb: row.get(13)?,
            lex_hash: row.get(14)?,
            embed_hash: row.get(15)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// Deletes topics and their `topics_fts` rows inside the caller's transaction.
pub fn delete_topics_tx(conn: &Connection, topic_pks: &[i64]) -> Result<(), AppError> {
    let mut del_fts = conn.prepare_cached("DELETE FROM topics_fts WHERE rowid = ?1")?;
    let mut del_topic = conn.prepare_cached("DELETE FROM topics WHERE id = ?1")?;
    for &pk in topic_pks {
        del_fts.execute(params![pk])?;
        del_topic.execute(params![pk])?;
    }
    Ok(())
}
