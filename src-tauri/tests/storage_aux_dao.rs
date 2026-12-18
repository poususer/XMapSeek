use xmapseek_lib::dto::ExclusionKind;
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::{
    count_vector_coverage, delete_inactive_model_embeddings, get_embedding, list_pending_topics,
    upsert_embedding_if_fresh,
};
use xmapseek_lib::storage::exclusions::{
    add_exclusion_and_materialize, list_exclusions, remove_exclusion_and_materialize,
};
use xmapseek_lib::storage::files::{get_file, upsert_file, UpsertFileInput};
use xmapseek_lib::storage::model_registry::{
    get_active_model, list_models, set_active_model, upsert_model, UpsertModelInput,
};
use xmapseek_lib::storage::topics::{insert_topic, NewTopic};
use xmapseek_lib::storage::Storage;

fn add_test_file(conn: &rusqlite::Connection, dir_id: i64, rel_path: &str) -> i64 {
    let subdir = rel_path
        .split('/')
        .next()
        .filter(|_| rel_path.contains('/'))
        .unwrap_or("")
        .to_lowercase();
    let file_name = rel_path.rsplit('/').next().unwrap().to_string();
    let file_stem = file_name.trim_end_matches(".xmind").to_string();
    upsert_file(
        conn,
        &UpsertFileInput {
            dir_id,
            rel_path: rel_path.to_string(),
            rel_key: rel_path.to_lowercase(),
            subdir,
            file_name,
            file_stem,
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("h".to_string()),
            format: "json".to_string(),
            parser_version: 1,
            sheet_count: 1,
            topic_count: 1,
            status: "ok".to_string(),
            last_error: None,
            excluded: false,
        },
    )
    .unwrap()
    .id
}

#[test]
fn exclusions_materialize_segment_safe_and_restore_on_remove() {
    let storage = Storage::open_in_memory().unwrap();
    let (dir_id, f_a, f_a_sub, f_ab, f_root) = storage
        .write(|conn| {
            let dir = insert_or_get_directory(conn, "D:/Maps", None)?;
            let f_a = add_test_file(conn, dir.id, "a/one.xmind");
            let f_a_sub = add_test_file(conn, dir.id, "a/sub/two.xmind");
            let f_ab = add_test_file(conn, dir.id, "ab/three.xmind");
            let f_root = add_test_file(conn, dir.id, "root.xmind");
            Ok((dir.id, f_a, f_a_sub, f_ab, f_root))
        })
        .unwrap();

    // Exclude dir "a": must match "a/*" but NOT "ab/*"
    let (ex_dir, ex_file) = storage
        .write(|conn| {
            let ex_dir = add_exclusion_and_materialize(conn, dir_id, ExclusionKind::Dir, "a")?;
            // Idempotent duplicate add
            let ex_dir_dup = add_exclusion_and_materialize(conn, dir_id, ExclusionKind::Dir, "a/")?;
            assert_eq!(ex_dir.id, ex_dir_dup.id);

            assert!(get_file(conn, f_a)?.unwrap().excluded);
            assert!(get_file(conn, f_a_sub)?.unwrap().excluded);
            assert!(!get_file(conn, f_ab)?.unwrap().excluded);
            assert!(!get_file(conn, f_root)?.unwrap().excluded);

            // Also add specific file exclusion inside "a"
            let ex_file =
                add_exclusion_and_materialize(conn, dir_id, ExclusionKind::File, "a/one.xmind")?;
            assert_eq!(list_exclusions(conn, Some(dir_id))?.len(), 2);
            Ok((ex_dir.id, ex_file.id))
        })
        .unwrap();

    // Remove dir exclusion "a" -> f_a_sub becomes visible, f_a stays excluded because of ex_file
    storage
        .write(|conn| {
            remove_exclusion_and_materialize(conn, ex_dir)?;
            assert!(get_file(conn, f_a)?.unwrap().excluded);
            assert!(!get_file(conn, f_a_sub)?.unwrap().excluded);

            remove_exclusion_and_materialize(conn, ex_file)?;
            assert!(!get_file(conn, f_a)?.unwrap().excluded);
            Ok(())
        })
        .unwrap();
}

#[test]
fn model_registry_and_embeddings_respect_hash_and_exclusions() {
    let storage = Storage::open_in_memory().unwrap();
    let (dir_id, file_id, pk1, pk2) = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:fast@v1#s1".to_string(),
                    kind: "onnx".to_string(),
                    tier: Some("fast".to_string()),
                    display_name: "BGE Small".to_string(),
                    dim: 4,
                    schema_version: 1,
                    config_json: "{}".to_string(),
                    is_active: true,
                },
            )?;
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:precise@v1#s1".to_string(),
                    kind: "onnx".to_string(),
                    tier: Some("precise".to_string()),
                    display_name: "BGE M3".to_string(),
                    dim: 4,
                    schema_version: 1,
                    config_json: "{}".to_string(),
                    is_active: false,
                },
            )?;
            assert_eq!(list_models(conn)?.len(), 2);
            assert_eq!(get_active_model(conn)?.unwrap().model_id, "onnx:fast@v1#s1");

            let dir = insert_or_get_directory(conn, "E:/Maps", None)?;
            let fid = add_test_file(conn, dir.id, "doc.xmind");
            let pk1 = insert_topic(
                conn,
                &NewTopic {
                    file_id: fid,
                    topic_id: "n1".to_string(),
                    parent_topic_id: None,
                    sheet_id: "s1".to_string(),
                    sheet_title: "Sheet".to_string(),
                    sheet_ordinal: 0,
                    kind: "root".to_string(),
                    title: "Node 1".to_string(),
                    notes_plain: String::new(),
                    labels_json: "[]".to_string(),
                    depth: 0,
                    sort_order: 0,
                    breadcrumb: "Sheet\x1FNode 1".to_string(),
                    lex_hash: "l1".to_string(),
                    embed_hash: "eh-current".to_string(),
                },
            )?;
            let pk2 = insert_topic(
                conn,
                &NewTopic {
                    file_id: fid,
                    topic_id: "n2".to_string(),
                    parent_topic_id: Some("n1".to_string()),
                    sheet_id: "s1".to_string(),
                    sheet_title: "Sheet".to_string(),
                    sheet_ordinal: 0,
                    kind: "attached".to_string(),
                    title: "Node 2".to_string(),
                    notes_plain: String::new(),
                    labels_json: "[]".to_string(),
                    depth: 1,
                    sort_order: 0,
                    breadcrumb: "Sheet\x1FNode 1\x1FNode 2".to_string(),
                    lex_hash: "l2".to_string(),
                    embed_hash: "eh-2".to_string(),
                },
            )?;

            Ok((dir.id, fid, pk1, pk2))
        })
        .unwrap();

    let model_id = "onnx:fast@v1#s1";

    storage
        .write(|conn| {
            // Initially both topics are pending
            let pending = list_pending_topics(conn, model_id, 10)?;
            assert_eq!(pending.len(), 2);
            assert_eq!(count_vector_coverage(conn, Some(model_id))?, (0, 2));

            // Stale hash is rejected (late write protection)
            let wrote_stale =
                upsert_embedding_if_fresh(conn, pk1, model_id, "eh-old", &[0.5, 0.5, 0.5, 0.5])?;
            assert!(!wrote_stale);

            // Fresh hash succeeds
            let wrote_fresh = upsert_embedding_if_fresh(
                conn,
                pk1,
                model_id,
                "eh-current",
                &[0.5, 0.5, 0.5, 0.5],
            )?;
            assert!(wrote_fresh);
            let loaded = get_embedding(conn, pk1, model_id)?.unwrap();
            assert_eq!(loaded.vec, vec![0.5, 0.5, 0.5, 0.5]);
            assert_eq!(count_vector_coverage(conn, Some(model_id))?, (1, 2));

            // Switch active model & cleanup old vectors
            assert!(set_active_model(conn, Some("onnx:precise@v1#s1"))?);
            assert_eq!(
                get_active_model(conn)?.unwrap().model_id,
                "onnx:precise@v1#s1"
            );
            let cleaned = delete_inactive_model_embeddings(conn, "onnx:precise@v1#s1")?;
            assert_eq!(cleaned, 1);

            // Exclude file -> eligible drops to 0 and late write for pk2 is rejected
            add_exclusion_and_materialize(conn, dir_id, ExclusionKind::File, "doc.xmind")?;
            assert_eq!(
                count_vector_coverage(conn, Some("onnx:precise@v1#s1"))?,
                (0, 0)
            );
            let wrote_excluded = upsert_embedding_if_fresh(
                conn,
                pk2,
                "onnx:precise@v1#s1",
                "eh-2",
                &[1.0, 0.0, 0.0, 0.0],
            )?;
            assert!(!wrote_excluded);
            let _ = file_id;
            Ok(())
        })
        .unwrap();
}
