use rusqlite::{params, Connection, OptionalExtension};

use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicLexRecord {
    pub topic_pk: i64,
    pub title_fold: String,
    pub notes_fold: String,
    pub labels_fold: String,
    pub pinyin_full: String,
    pub pinyin_init: String,
    pub lex_version: i32,
}

pub fn upsert_topic_lex(conn: &Connection, record: &TopicLexRecord) -> Result<(), AppError> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO topic_lex(
            topic_pk, title_fold, notes_fold, labels_fold, pinyin_full, pinyin_init, lex_version
         ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(topic_pk) DO UPDATE SET
            title_fold = excluded.title_fold,
            notes_fold = excluded.notes_fold,
            labels_fold = excluded.labels_fold,
            pinyin_full = excluded.pinyin_full,
            pinyin_init = excluded.pinyin_init,
            lex_version = excluded.lex_version",
    )?;
    stmt.execute(params![
        record.topic_pk,
        record.title_fold,
        record.notes_fold,
        record.labels_fold,
        record.pinyin_full,
        record.pinyin_init,
        record.lex_version,
    ])?;
    Ok(())
}

pub fn get_topic_lex(conn: &Connection, topic_pk: i64) -> Result<Option<TopicLexRecord>, AppError> {
    conn.query_row(
        "SELECT topic_pk, title_fold, notes_fold, labels_fold, pinyin_full, pinyin_init, lex_version
         FROM topic_lex WHERE topic_pk = ?1",
        params![topic_pk],
        |row| {
            Ok(TopicLexRecord {
                topic_pk: row.get(0)?,
                title_fold: row.get(1)?,
                notes_fold: row.get(2)?,
                labels_fold: row.get(3)?,
                pinyin_full: row.get(4)?,
                pinyin_init: row.get(5)?,
                lex_version: row.get(6)?,
            })
        },
    )
    .optional()
    .map_err(AppError::from)
}
