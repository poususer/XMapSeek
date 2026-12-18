use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use xmapseek_lib::dto::DirectoryState;
use xmapseek_lib::storage::directories::{
    delete_directory, insert_or_get_directory, list_directories, set_directory_enabled,
    set_directory_state,
};
use xmapseek_lib::storage::files::{delete_file, get_file, upsert_file, UpsertFileInput};
use xmapseek_lib::storage::fts::{query_fts_candidates, sync_lex_and_fts_tx};
use xmapseek_lib::storage::lex::{get_topic_lex, TopicLexRecord};
use xmapseek_lib::storage::topics::{
    insert_topic, list_topics_by_file, update_topic_structure, NewTopic, TopicStructureUpdate,
};
use xmapseek_lib::storage::Storage;

fn sample_file(dir_id: i64, rel_path: &str, stem: &str) -> UpsertFileInput {
    UpsertFileInput {
        dir_id,
        rel_path: rel_path.to_string(),
        rel_key: rel_path.to_lowercase(),
        subdir: rel_path
            .split('/')
            .next()
            .filter(|_| rel_path.contains('/'))
            .unwrap_or("")
            .to_lowercase(),
        file_name: format!("{stem}.xmind"),
        file_stem: stem.to_string(),
        file_size: 1024,
        mtime_ms: 1_700_000_000_000,
        file_hash: Some("hash1".to_string()),
        format: "json".to_string(),
        parser_version: 1,
        sheet_count: 1,
        topic_count: 2,
        status: "ok".to_string(),
        last_error: None,
        excluded: false,
    }
}

#[test]
fn core_dao_crud_fts_sync_and_cascade_delete() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("xms_core_dao_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("core.db");
    let storage = Storage::open(&db_path).unwrap();

    let (dir_id, file1_id, file2_id, pk1) = storage
        .write(|conn| {
            let d1 = insert_or_get_directory(conn, "C:/Maps", Some("Maps"))?;
            let d1_again = insert_or_get_directory(conn, "C:/Maps", Some("Ignored"))?;
            assert_eq!(d1.id, d1_again.id);

            set_directory_state(conn, d1.id, DirectoryState::Watching)?;
            set_directory_enabled(conn, d1.id, true)?;

            let f1 = upsert_file(conn, &sample_file(d1.id, "work/alpha.xmind", "alpha"))?;
            assert_eq!(f1.rev, 1);
            let f1_upd = upsert_file(conn, &sample_file(d1.id, "work/alpha.xmind", "alpha"))?;
            assert_eq!(f1_upd.rev, 2);

            let f2 = upsert_file(conn, &sample_file(d1.id, "beta.xmind", "beta"))?;

            let pk1 = insert_topic(
                conn,
                &NewTopic {
                    file_id: f1.id,
                    topic_id: "t1".to_string(),
                    parent_topic_id: None,
                    sheet_id: "s1".to_string(),
                    sheet_title: "Main".to_string(),
                    sheet_ordinal: 0,
                    kind: "root".to_string(),
                    title: "中文检索".to_string(),
                    notes_plain: "FastAPI notes".to_string(),
                    labels_json: "[\"core\"]".to_string(),
                    depth: 0,
                    sort_order: 0,
                    breadcrumb: "Main\x1F中文检索".to_string(),
                    lex_hash: "lh1".to_string(),
                    embed_hash: "eh1".to_string(),
                },
            )?;

            sync_lex_and_fts_tx(
                conn,
                &TopicLexRecord {
                    topic_pk: pk1,
                    title_fold: "中文检索".to_string(),
                    notes_fold: "fastapi notes".to_string(),
                    labels_fold: "core".to_string(),
                    pinyin_full: "zhongwenjiansuo".to_string(),
                    pinyin_init: "zwjs".to_string(),
                    lex_version: 1,
                },
                "t004e2d t006587 t004e2d006587",
            )?;

            let pk2 = insert_topic(
                conn,
                &NewTopic {
                    file_id: f2.id,
                    topic_id: "t2".to_string(),
                    parent_topic_id: None,
                    sheet_id: "s2".to_string(),
                    sheet_title: "Sheet2".to_string(),
                    sheet_ordinal: 0,
                    kind: "root".to_string(),
                    title: "Beta Root".to_string(),
                    notes_plain: String::new(),
                    labels_json: "[]".to_string(),
                    depth: 0,
                    sort_order: 0,
                    breadcrumb: "Sheet2\x1FBeta Root".to_string(),
                    lex_hash: "lh2".to_string(),
                    embed_hash: "eh2".to_string(),
                },
            )?;
            sync_lex_and_fts_tx(
                conn,
                &TopicLexRecord {
                    topic_pk: pk2,
                    title_fold: "beta root".to_string(),
                    notes_fold: String::new(),
                    labels_fold: String::new(),
                    pinyin_full: String::new(),
                    pinyin_init: String::new(),
                    lex_version: 1,
                },
                "t000062 t000065 t000062000065",
            )?;

            update_topic_structure(
                conn,
                &TopicStructureUpdate {
                    topic_pk: pk1,
                    parent_topic_id: None,
                    sheet_id: "s1",
                    sheet_title: "Main",
                    sheet_ordinal: 0,
                    depth: 0,
                    sort_order: 5,
                    breadcrumb: "Main\x1F中文检索",
                },
            )?;
            Ok((d1.id, f1.id, f2.id, pk1))
        })
        .unwrap();

    // Independent WAL read connection
    storage
        .read(|conn| {
            let dirs = list_directories(conn)?;
            assert_eq!(dirs.len(), 1);
            assert_eq!(dirs[0].file_count, 2);
            assert_eq!(dirs[0].state, DirectoryState::Watching);

            let candidates = query_fts_candidates(conn, "t004e2d006587", 10)?;
            assert_eq!(candidates, vec![pk1]);

            let lex = get_topic_lex(conn, pk1)?.unwrap();
            assert_eq!(lex.pinyin_init, "zwjs");

            let topics = list_topics_by_file(conn, file1_id)?;
            assert_eq!(topics.len(), 1);
            assert_eq!(topics[0].sort_order, 5);
            Ok(())
        })
        .unwrap();

    // Cascade delete file1 -> topics, topic_lex, topics_fts cleaned; file2 remains
    storage
        .write(|conn| {
            assert!(delete_file(conn, file1_id)?);
            assert!(get_file(conn, file1_id)?.is_none());
            assert!(get_topic_lex(conn, pk1)?.is_none());
            let remaining_fts: i64 =
                conn.query_row("SELECT COUNT(*) FROM topics_fts", [], |r| r.get(0))?;
            assert_eq!(remaining_fts, 1);
            Ok(())
        })
        .unwrap();

    // Cascade delete directory -> file2 & remaining topics_fts cleaned
    storage
        .write(|conn| {
            assert!(delete_directory(conn, dir_id)?);
            assert!(get_file(conn, file2_id)?.is_none());
            let remaining_topics: i64 =
                conn.query_row("SELECT COUNT(*) FROM topics", [], |r| r.get(0))?;
            let remaining_fts: i64 =
                conn.query_row("SELECT COUNT(*) FROM topics_fts", [], |r| r.get(0))?;
            assert_eq!(remaining_topics, 0);
            assert_eq!(remaining_fts, 0);
            Ok(())
        })
        .unwrap();

    drop(storage);
    let _ = fs::remove_dir_all(dir);
}
