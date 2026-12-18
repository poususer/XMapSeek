use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use xmapseek_lib::dto::{SemanticProvider, TopicKind};
use xmapseek_lib::error::AppError;
use xmapseek_lib::library::diff::{apply_file_diff, commit_embedding_if_fresh, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::semantic::vector::fetch_pending_embed_topics;
use xmapseek_lib::semantic::worker::{
    NoopSemanticSink, QueryActivityGate, SemanticWorker, WorkerConfig,
};
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, Purpose};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::{
    count_vector_coverage, get_embedding, list_pending_topics,
};
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::topics::list_topics_by_file;
use xmapseek_lib::storage::Storage;

struct DeterministicHashEmbedder {
    spec: ModelSpec,
}

impl DeterministicHashEmbedder {
    fn new(model_id: &str) -> Self {
        Self {
            spec: ModelSpec {
                model_id: model_id.into(),
                provider: SemanticProvider::Onnx,
                tier: None,
                display_name: "G5-Deterministic".into(),
                dim: 4,
                max_tokens: 128,
                locality: Locality::LocalOnnx,
                schema_version: 1,
            },
        }
    }
}

impl Embedder for DeterministicHashEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        Ok(texts
            .iter()
            .map(|t| {
                let mut acc = [0.1_f32, 0.2, 0.3, 0.4];
                for (i, b) in t.bytes().enumerate() {
                    acc[i % 4] += (b as f32) / 255.0;
                }
                acc.to_vec()
            })
            .collect())
    }
}

fn node(id: &str, title: &str, notes: &str, children: Vec<ParsedTopic>) -> ParsedTopic {
    ParsedTopic {
        id: id.into(),
        kind: TopicKind::Attached,
        title: title.into(),
        notes_plain: notes.into(),
        labels: vec![],
        children,
    }
}

fn parsed_tree(children: Vec<ParsedTopic>) -> ParsedFile {
    ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "ROOT".into(),
                kind: TopicKind::Root,
                title: "CanvasRoot".into(),
                notes_plain: String::new(),
                labels: vec![],
                children,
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
        file_stem: stem.into(),
        file_size: 100,
        mtime_ms: 1,
        file_hash: Some(hash.into()),
        format: "json".into(),
        parser_version: 1,
        sheet_count: 1,
    }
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

fn snapshot_vectors(storage: &Storage, file_id: i64, model_id: &str) -> HashMap<String, Vec<f32>> {
    let topics = storage
        .read(|conn| list_topics_by_file(conn, file_id))
        .unwrap();
    let mut map = HashMap::new();
    for t in topics {
        if let Some(rec) = storage
            .read(|conn| get_embedding(conn, t.id, model_id))
            .unwrap()
        {
            map.insert(t.topic_id, rec.vec);
        }
    }
    map
}

#[test]
fn gate_g5_vectors_backfill_reparent_same_named_parents_and_late_write_guard() {
    let storage = Storage::open_in_memory().unwrap();
    let model_id = "onnx:g5@1#s1";
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "G5".into(),
                    dim: 4,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/G5Vectors", None)?.id)
        })
        .unwrap();

    let worker = SemanticWorker::start(
        storage.clone(),
        WorkerConfig {
            batch_size: 16,
            idle_poll_interval: Duration::from_secs(30),
            ..Default::default()
        },
        QueryActivityGate::new(),
        Arc::new(NoopSemanticSink),
    );
    worker.set_embedder(Some(Arc::new(DeterministicHashEmbedder::new(model_id))));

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
    let out_base = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h0"),
        &flatten_parsed_file("g5", &base, &limits).unwrap(),
    )
    .unwrap();
    let file_id = out_base.file.id;
    worker.drain_sync();
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(model_id)))
            .unwrap(),
        (6, 6)
    );

    // 1. Rename B title -> pending = {B, C}
    let step1 = parsed_tree(vec![
        node(
            "A",
            "A",
            "",
            vec![node(
                "B",
                "B_new",
                "b-note",
                vec![node("C", "C", "", vec![])],
            )],
        ),
        node("D", "D", "", vec![node("E", "E", "", vec![])]),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h1"),
        &flatten_parsed_file("g5", &step1, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into(), "C".into()])
    );
    worker.drain_sync();
    assert!(pending_topic_ids(&storage, file_id, model_id).is_empty());

    // 2. Move B under D -> pending = {B, C}
    let step2 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node("E", "E", "", vec![]),
                node("B", "B_new", "b-note", vec![node("C", "C", "", vec![])]),
            ],
        ),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h2"),
        &flatten_parsed_file("g5", &step2, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into(), "C".into()])
    );
    worker.drain_sync();

    // 3. Reorder siblings (B before E) -> pending = empty
    let step3 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node("B", "B_new", "b-note", vec![node("C", "C", "", vec![])]),
                node("E", "E", "", vec![]),
            ],
        ),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h3"),
        &flatten_parsed_file("g5", &step3, &limits).unwrap(),
    )
    .unwrap();
    assert!(pending_topic_ids(&storage, file_id, model_id).is_empty());

    // 4. Edit B notes only -> pending = {B}; also test late stale write guard!
    let b_before = storage
        .read(|conn| list_topics_by_file(conn, file_id))
        .unwrap()
        .into_iter()
        .find(|t| t.topic_id == "B")
        .unwrap();
    let old_b_vec = snapshot_vectors(&storage, file_id, model_id)["B"].clone();

    let step4 = parsed_tree(vec![
        node("A", "A", "", vec![]),
        node(
            "D",
            "D",
            "",
            vec![
                node(
                    "B",
                    "B_new",
                    "b-note-updated",
                    vec![node("C", "C", "", vec![])],
                ),
                node("E", "E", "", vec![]),
            ],
        ),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h4"),
        &flatten_parsed_file("g5", &step4, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["B".into()])
    );
    worker.drain_sync();

    // Late write with old embed_hash must be rejected and NOT overwrite the new vector.
    let late_accepted = commit_embedding_if_fresh(
        &storage,
        b_before.id,
        model_id,
        &b_before.embed_hash,
        &[0.9, 0.1, 0.0, 0.0],
    )
    .unwrap();
    assert!(!late_accepted);
    let new_b_vec = snapshot_vectors(&storage, file_id, model_id)["B"].clone();
    assert_ne!(new_b_vec, vec![0.9, 0.1, 0.0, 0.0]);
    assert_ne!(new_b_vec, old_b_vec);

    // 5. Same-named parents move: swap subtrees between two parents both titled "SameParent"
    let same_base = parsed_tree(vec![
        node(
            "P1",
            "SameParent",
            "",
            vec![node("X", "Child", "", vec![node("X1", "Leaf", "", vec![])])],
        ),
        node("P2", "SameParent", "", vec![]),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h5"),
        &flatten_parsed_file("g5", &same_base, &limits).unwrap(),
    )
    .unwrap();
    worker.drain_sync();
    let same_moved = parsed_tree(vec![
        node("P1", "SameParent", "", vec![]),
        node(
            "P2",
            "SameParent",
            "",
            vec![node("X", "Child", "", vec![node("X1", "Leaf", "", vec![])])],
        ),
    ]);
    apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5", "h6"),
        &flatten_parsed_file("g5", &same_moved, &limits).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pending_topic_ids(&storage, file_id, model_id),
        BTreeSet::from(["X".into(), "X1".into()])
    );
    worker.drain_sync();

    // 6. File rename invalidates entire file's topics & worker restores full coverage.
    let renamed_file = flatten_parsed_file("g5_renamed", &same_moved, &limits).unwrap();
    storage
        .write(|conn| {
            conn.execute("DELETE FROM files WHERE id = ?1", [file_id])?;
            Ok(())
        })
        .unwrap();
    let renamed_out = apply_file_diff(
        &storage,
        &file_meta(dir_id, "g5_renamed", "h6"),
        &renamed_file,
    )
    .unwrap();
    let renamed_file_id = renamed_out.file.id;
    assert_eq!(
        pending_topic_ids(&storage, renamed_file_id, model_id).len(),
        5
    );
    let pending_check = storage
        .read(|conn| fetch_pending_embed_topics(conn, model_id, 100))
        .unwrap();
    assert_eq!(pending_check.len(), 5);
    worker.drain_sync();
    assert_eq!(
        storage
            .read(|conn| count_vector_coverage(conn, Some(model_id)))
            .unwrap(),
        (5, 5)
    );

    worker.shutdown();
}
