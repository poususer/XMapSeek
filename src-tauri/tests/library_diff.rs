mod fixtures;

use fixtures::FixtureTopic;
use xmapseek_lib::dto::TopicKind;
use xmapseek_lib::library::diff::{apply_file_diff, commit_embedding_if_fresh, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::{get_embedding, list_pending_topics};
use xmapseek_lib::storage::lex::get_topic_lex;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

fn to_parsed(root: ParsedTopic) -> ParsedFile {
    ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".to_string(),
            title: "Main".to_string(),
            ordinal: 0,
            root,
        }],
    }
}

fn meta(dir_id: i64, stem: &str, hash: &str) -> FileMetaInput {
    FileMetaInput {
        dir_id,
        rel_path: format!("{stem}.xmind"),
        rel_key: format!("{stem}.xmind").to_lowercase(),
        subdir: String::new(),
        file_name: format!("{stem}.xmind"),
        file_stem: stem.to_string(),
        file_size: 100,
        mtime_ms: 1000,
        file_hash: Some(hash.to_string()),
        format: "json".to_string(),
        parser_version: 1,
        sheet_count: 1,
    }
}

#[test]
fn diff_separates_lex_embed_and_structure_updates_and_rejects_late_vectors() {
    let _ = FixtureTopic::simple("x", "y");
    let storage = Storage::open_in_memory().unwrap();
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:fast@v1#s1".to_string(),
                    kind: "onnx".to_string(),
                    tier: Some("fast".to_string()),
                    display_name: "Fast".to_string(),
                    dim: 2,
                    schema_version: 1,
                    config_json: "{}".to_string(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/Diff", None)?.id)
        })
        .unwrap();

    let tree_v1 = ParsedTopic {
        id: "A".into(),
        kind: TopicKind::Root,
        title: "A".into(),
        notes_plain: String::new(),
        labels: vec![],
        children: vec![
            ParsedTopic {
                id: "B".into(),
                kind: TopicKind::Attached,
                title: "B".into(),
                notes_plain: "n1".into(),
                labels: vec![],
                children: vec![ParsedTopic {
                    id: "C".into(),
                    kind: TopicKind::Attached,
                    title: "C".into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![],
                }],
            },
            ParsedTopic {
                id: "D".into(),
                kind: TopicKind::Attached,
                title: "D".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
        ],
    };

    let flat_v1 =
        flatten_parsed_file("map", &to_parsed(tree_v1), &ParserLimits::default()).unwrap();
    let out1 = apply_file_diff(&storage, &meta(dir_id, "map", "h1"), &flat_v1).unwrap();
    assert_eq!(out1.file.rev, 1);
    assert_eq!(out1.inserted_topic_ids.len(), 4);

    // Populate initial embeddings for all 4 topics
    let topics_v1 = storage
        .read(|conn| list_topics_by_file(conn, out1.file.id))
        .unwrap();
    for t in &topics_v1 {
        assert!(commit_embedding_if_fresh(
            &storage,
            t.id,
            "onnx:fast@v1#s1",
            &t.embed_hash,
            &[0.6, 0.8]
        )
        .unwrap());
    }
    let b_v1 = topics_v1
        .iter()
        .find(|t| t.topic_id == "B")
        .unwrap()
        .clone();

    // v2: Reorder B and D only -> zero lex rewrite, zero embed change, structure-only updated, rev=2
    let tree_v2 = ParsedTopic {
        id: "A".into(),
        kind: TopicKind::Root,
        title: "A".into(),
        notes_plain: String::new(),
        labels: vec![],
        children: vec![
            ParsedTopic {
                id: "D".into(),
                kind: TopicKind::Attached,
                title: "D".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
            ParsedTopic {
                id: "B".into(),
                kind: TopicKind::Attached,
                title: "B".into(),
                notes_plain: "n1".into(),
                labels: vec![],
                children: vec![ParsedTopic {
                    id: "C".into(),
                    kind: TopicKind::Attached,
                    title: "C".into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![],
                }],
            },
        ],
    };
    let flat_v2 =
        flatten_parsed_file("map", &to_parsed(tree_v2), &ParserLimits::default()).unwrap();
    let out2 = apply_file_diff(&storage, &meta(dir_id, "map", "h2"), &flat_v2).unwrap();
    assert_eq!(out2.file.rev, 2);
    assert!(out2.lex_rewritten_topic_ids.is_empty());
    assert!(out2.embed_changed_topic_ids.is_empty());
    assert_eq!(out2.structure_only_topic_ids.len(), 2);
    assert!(storage
        .read(|conn| list_pending_topics(conn, "onnx:fast@v1#s1", 100))
        .unwrap()
        .is_empty());

    // v3: Rename B -> B2: B lex+embed changed, C embed changed (lex NOT rewritten for C)
    let tree_v3 = ParsedTopic {
        id: "A".into(),
        kind: TopicKind::Root,
        title: "A".into(),
        notes_plain: String::new(),
        labels: vec![],
        children: vec![
            ParsedTopic {
                id: "D".into(),
                kind: TopicKind::Attached,
                title: "D".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
            ParsedTopic {
                id: "B".into(),
                kind: TopicKind::Attached,
                title: "B2".into(),
                notes_plain: "n1".into(),
                labels: vec![],
                children: vec![ParsedTopic {
                    id: "C".into(),
                    kind: TopicKind::Attached,
                    title: "C".into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![],
                }],
            },
        ],
    };
    let flat_v3 =
        flatten_parsed_file("map", &to_parsed(tree_v3), &ParserLimits::default()).unwrap();
    let out3 = apply_file_diff(&storage, &meta(dir_id, "map", "h3"), &flat_v3).unwrap();
    assert_eq!(out3.file.rev, 3);
    assert_eq!(out3.lex_rewritten_topic_ids, vec!["B".to_string()]);
    assert_eq!(
        out3.embed_changed_topic_ids,
        vec!["B".to_string(), "C".to_string()]
    );

    let b_lex = storage
        .read(|conn| get_topic_lex(conn, b_v1.id))
        .unwrap()
        .unwrap();
    assert_eq!(b_lex.title_fold, "b2");

    // Late embedding computed with v1's stale embed_hash must be rejected!
    let accepted_late = commit_embedding_if_fresh(
        &storage,
        b_v1.id,
        "onnx:fast@v1#s1",
        &b_v1.embed_hash,
        &[1.0, 0.0],
    )
    .unwrap();
    assert!(!accepted_late);
    // Stored embedding for B still has v1's hash, not overwritten
    let stored = storage
        .read(|conn| get_embedding(conn, b_v1.id, "onnx:fast@v1#s1"))
        .unwrap()
        .unwrap();
    assert_eq!(stored.vec, vec![0.6, 0.8]);
}
