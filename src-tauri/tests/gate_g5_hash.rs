use std::collections::BTreeSet;

use xmapseek_lib::dto::TopicKind;
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::{list_pending_topics, upsert_embedding_if_fresh};
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

fn node(id: &str, title: &str, notes: &str, children: Vec<ParsedTopic>) -> ParsedTopic {
    ParsedTopic {
        id: id.to_string(),
        kind: TopicKind::Attached,
        title: title.to_string(),
        notes_plain: notes.to_string(),
        labels: vec![],
        children,
    }
}

fn parsed_tree(root_children: Vec<ParsedTopic>) -> ParsedFile {
    ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".to_string(),
            title: "Main".to_string(),
            ordinal: 0,
            root: ParsedTopic {
                id: "ROOT".to_string(),
                kind: TopicKind::Root,
                title: "CanvasRoot".to_string(),
                notes_plain: String::new(),
                labels: vec![],
                children: root_children,
            },
        }],
    }
}

fn file_meta(dir_id: i64, stem: &str, hash: &str) -> FileMetaInput {
    FileMetaInput {
        dir_id,
        rel_path: format!("{stem}.xmind"),
        rel_key: format!("{stem}.xmind").to_lowercase(),
        subdir: String::new(),
        file_name: format!("{stem}.xmind"),
        file_stem: stem.to_string(),
        file_size: 100,
        mtime_ms: 1,
        file_hash: Some(hash.to_string()),
        format: "json".to_string(),
        parser_version: 1,
        sheet_count: 1,
    }
}

fn fill_all_embeddings(storage: &Storage, file_id: i64, model_id: &str) {
    let topics = storage
        .read(|conn| list_topics_by_file(conn, file_id))
        .unwrap();
    storage
        .write(|conn| {
            for t in &topics {
                upsert_embedding_if_fresh(conn, t.id, model_id, &t.embed_hash, &[1.0, 0.0])?;
            }
            Ok(())
        })
        .unwrap();
}

fn pending_topic_ids(storage: &Storage, file_id: i64, model_id: &str) -> BTreeSet<String> {
    let topics = storage
        .read(|conn| list_topics_by_file(conn, file_id))
        .unwrap();
    let pending_pks: BTreeSet<i64> = storage
        .read(|conn| list_pending_topics(conn, model_id, 1000))
        .unwrap()
        .into_iter()
        .map(|(pk, _)| pk)
        .collect();
    topics
        .into_iter()
        .filter(|t| pending_pks.contains(&t.id))
        .map(|t| t.topic_id)
        .collect()
}

#[test]
fn gate_g5_hash_incremental_pending_sets_and_lex_rewrites() {
    let storage = Storage::open_in_memory().unwrap();
    let model_id = "onnx:fast@v1#s1";
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.to_string(),
                    kind: "onnx".to_string(),
                    tier: Some("fast".to_string()),
                    display_name: "Fast".to_string(),
                    dim: 2,
                    schema_version: 1,
                    config_json: "{}".to_string(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/G5", None)?.id)
        })
        .unwrap();

    // Base: A->B->C, D->E
    let limits = ParserLimits::default();
    let base = parsed_tree(vec![
        node(
            "A",
            "A",
            "",
            vec![node("B", "B", "b-note", vec![node("C", "C", "", vec![])])],
        ),
        node("D", "D", "", vec![node("E", "E", "", vec![])]),
    ]);
    let flat_base = flatten_parsed_file("g5", &base, &limits).unwrap();
    let out_base = apply_file_diff(&storage, &file_meta(dir_id, "g5", "h0"), &flat_base).unwrap();
    let file_id = out_base.file.id;
    fill_all_embeddings(&storage, file_id, model_id);
    assert!(pending_topic_ids(&storage, file_id, model_id).is_empty());

    // 1. Rename B title -> pending = {B, C}, lex = {B}
    let step1 = parsed_tree(vec![
        node(
            "A",
            "A",
            "",
            vec![node(
                "B",
                "B_renamed",
                "b-note",
                vec![node("C", "C", "", vec![])],
            )],
        ),
        node("D", "D", "", vec![node("E", "E", "", vec![])]),
    ]);
    let out1 = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h1"),
        &flatten_parsed_file("g5", &step1, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        out1.embed_changed_topic_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["B".into(), "C".into()])
    );
    assert_eq!(out1.lex_rewritten_topic_ids, vec!["B".to_string()]);
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into(), "C".into()])
    );
    fill_all_embeddings(&storage, file_id, model_id);

    // 2. Move B under D -> pending = {B, C}, lex = empty
    let step2 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node("E", "E", "", vec![]),
                node("B", "B_renamed", "b-note", vec![node("C", "C", "", vec![])]),
            ],
        ),
    ]);
    let out2 = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h2"),
        &flatten_parsed_file("g5", &step2, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        out2.embed_changed_topic_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["B".into(), "C".into()])
    );
    assert!(out2.lex_rewritten_topic_ids.is_empty());
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into(), "C".into()])
    );
    fill_all_embeddings(&storage, file_id, model_id);

    // 3. Reorder siblings (B before E under D) -> pending = empty, lex = empty
    let step3 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node("B", "B_renamed", "b-note", vec![node("C", "C", "", vec![])]),
                node("E", "E", "", vec![]),
            ],
        ),
    ]);
    let out3 = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h3"),
        &flatten_parsed_file("g5", &step3, &limits).unwrap(),
    )
    .unwrap();
    assert!(out3.embed_changed_topic_ids.is_empty());
    assert!(out3.lex_rewritten_topic_ids.is_empty());
    assert!(pending_topic_ids(&storage, file_id, model_id).is_empty());

    // 4. Edit only B notes -> pending = {B}, lex = {B}
    let step4 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node(
                    "B",
                    "B_renamed",
                    "b-note-updated",
                    vec![node("C", "C", "", vec![])],
                ),
                node("E", "E", "", vec![]),
            ],
        ),
    ]);
    let out4 = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h4"),
        &flatten_parsed_file("g5", &step4, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(out4.embed_changed_topic_ids, vec!["B".to_string()]);
    assert_eq!(out4.lex_rewritten_topic_ids, vec!["B".to_string()]);
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into()])
    );
    fill_all_embeddings(&storage, file_id, model_id);

    // 5. Move subtree between two same-named parents P1("Same") and P2("Same")
    let step5a = parsed_tree(vec![
        node(
            "P1",
            "Same",
            "",
            vec![node(
                "X",
                "ChildX",
                "",
                vec![node("X1", "LeafX", "", vec![])],
            )],
        ),
        node("P2", "Same", "", vec![]),
    ]);
    let out5a = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h5a"),
        &flatten_parsed_file("g5", &step5a, &limits).unwrap(),
    )
    .unwrap();
    fill_all_embeddings(&storage, out5a.file.id, model_id);
    assert!(pending_topic_ids(&storage, out5a.file.id, model_id).is_empty());

    // Move X (with child X1) from P1("Same") to P2("Same")
    let step5b = parsed_tree(vec![
        node("P1", "Same", "", vec![]),
        node(
            "P2",
            "Same",
            "",
            vec![node(
                "X",
                "ChildX",
                "",
                vec![node("X1", "LeafX", "", vec![])],
            )],
        ),
    ]);
    let out5b = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h5b"),
        &flatten_parsed_file("g5", &step5b, &limits).unwrap(),
    )
    .unwrap();
    assert!(out5b.lex_rewritten_topic_ids.is_empty());
    assert_eq!(
        out5b
            .reparented_topic_ids
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["X".into(), "X1".into()])
    );
    assert_eq!(
        pending_topic_ids(&storage, out5b.file.id, model_id),
        BTreeSet::from(["X".into(), "X1".into()])
    );
    fill_all_embeddings(&storage, out5b.file.id, model_id);

    // 6. File stem rename -> all topics in file change embed_hash, zero lex rewrites
    let out6 = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5_renamed", "h5b"),
        &flatten_parsed_file("g5_renamed", &step5b, &limits).unwrap(),
    )
    .unwrap();
    // Since rel_key changed (new file record), all 5 topics are inserted/pending;
    // Also verify flatten hashes directly against step5b ("g5") to confirm every node's embed_hash changed while lex_hash stayed identical.
    let old_flat = flatten_parsed_file("g5", &step5b, &limits).unwrap();
    let new_flat = flatten_parsed_file("g5_renamed", &step5b, &limits).unwrap();
    for (o, n) in old_flat.iter().zip(new_flat.iter()) {
        assert_eq!(o.lex_hash, n.lex_hash);
        assert_ne!(o.embed_hash, n.embed_hash);
    }
    assert_eq!(out6.embed_changed_topic_ids.len(), 5);
}
