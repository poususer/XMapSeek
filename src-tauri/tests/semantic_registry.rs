use xmapseek_lib::dto::{ModelTier, SemanticProvider};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::semantic::{
    compute_model_id, l2_normalize_in_place, short_config_digest, validate_and_normalize_vector,
};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::embeddings::{
    count_vector_coverage, list_pending_topics, upsert_embedding_if_fresh,
};
use xmapseek_lib::storage::files::{upsert_file, UpsertFileInput};
use xmapseek_lib::storage::model_registry::{
    get_active_model, set_active_model, upsert_model, UpsertModelInput,
};
use xmapseek_lib::storage::topics::{insert_topic, NewTopic};
use xmapseek_lib::storage::Storage;

#[test]
fn model_id_changes_with_provider_model_revision_or_schema() {
    let base = compute_model_id(SemanticProvider::Onnx, "bge-small-zh-v1.5", "rev1", 1);
    let diff_rev = compute_model_id(SemanticProvider::Onnx, "bge-small-zh-v1.5", "rev2", 1);
    let diff_schema = compute_model_id(SemanticProvider::Onnx, "bge-small-zh-v1.5", "rev1", 2);
    let diff_provider = compute_model_id(SemanticProvider::Ollama, "bge-small-zh-v1.5", "rev1", 1);
    let diff_name = compute_model_id(SemanticProvider::Onnx, "multilingual-e5-base", "rev1", 1);

    assert_ne!(base, diff_rev);
    assert_ne!(base, diff_schema);
    assert_ne!(base, diff_provider);
    assert_ne!(base, diff_name);
    assert_eq!(base, "onnx:bge-small-zh-v1.5@rev1#s1");
    assert_ne!(
        short_config_digest(&["http://127.0.0.1:11434"]),
        short_config_digest(&["http://127.0.0.1:11435"])
    );
}

#[test]
fn l2_normalize_and_validation_reject_invalid_vectors() {
    let mut empty: Vec<f32> = vec![];
    assert_eq!(
        l2_normalize_in_place(&mut empty).unwrap_err().code,
        ErrorCode::ProviderError
    );

    let mut zero = vec![0.0_f32, 0.0, 0.0];
    assert_eq!(
        l2_normalize_in_place(&mut zero).unwrap_err().code,
        ErrorCode::ProviderError
    );

    let mut non_finite = vec![1.0_f32, f32::NAN, 0.0];
    assert_eq!(
        l2_normalize_in_place(&mut non_finite).unwrap_err().code,
        ErrorCode::ProviderError
    );

    assert_eq!(
        validate_and_normalize_vector(vec![1.0, 2.0], Some(3))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );

    let normed = validate_and_normalize_vector(vec![3.0, 4.0], Some(2)).unwrap();
    assert!((normed[0] - 0.6).abs() < 1e-6);
    assert!((normed[1] - 0.8).abs() < 1e-6);
}

#[test]
fn pending_rule_tracks_active_model_and_embed_hash() {
    let storage = Storage::open_in_memory().unwrap();
    let (tpk1, tpk2) = storage
        .write(|conn| {
            let dir = insert_or_get_directory(conn, "C:/SemReg", None)?;
            let file = upsert_file(
                conn,
                &UpsertFileInput {
                    dir_id: dir.id,
                    rel_path: "a.xmind".into(),
                    rel_key: "a.xmind".into(),
                    subdir: String::new(),
                    file_name: "a.xmind".into(),
                    file_stem: "a".into(),
                    file_size: 100,
                    mtime_ms: 1,
                    file_hash: Some("fh1".into()),
                    format: "json".into(),
                    parser_version: 1,
                    sheet_count: 1,
                    topic_count: 2,
                    status: "ok".into(),
                    last_error: None,
                    excluded: false,
                },
            )?;
            let t1 = insert_topic(
                conn,
                &NewTopic {
                    file_id: file.id,
                    topic_id: "t1".into(),
                    parent_topic_id: None,
                    sheet_id: "s1".into(),
                    sheet_title: "Main".into(),
                    sheet_ordinal: 0,
                    kind: "root".into(),
                    title: "Root".into(),
                    notes_plain: String::new(),
                    labels_json: "[]".into(),
                    depth: 0,
                    sort_order: 0,
                    breadcrumb: "Main\x1FRoot".into(),
                    lex_hash: "lh1".into(),
                    embed_hash: "eh1".into(),
                },
            )?;
            let t2 = insert_topic(
                conn,
                &NewTopic {
                    file_id: file.id,
                    topic_id: "t2".into(),
                    parent_topic_id: Some("t1".into()),
                    sheet_id: "s1".into(),
                    sheet_title: "Main".into(),
                    sheet_ordinal: 0,
                    kind: "attached".into(),
                    title: "Child".into(),
                    notes_plain: String::new(),
                    labels_json: "[]".into(),
                    depth: 1,
                    sort_order: 0,
                    breadcrumb: "Main\x1FRoot\x1FChild".into(),
                    lex_hash: "lh2".into(),
                    embed_hash: "eh2".into(),
                },
            )?;

            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:fast@r1#s1".into(),
                    kind: "onnx".into(),
                    tier: Some(format!("{:?}", ModelTier::Fast).to_lowercase()),
                    display_name: "Fast".into(),
                    dim: 2,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            upsert_embedding_if_fresh(conn, t1, "onnx:fast@r1#s1", "eh1", &[1.0, 0.0])?;
            Ok((t1, t2))
        })
        .unwrap();

    let pending = storage
        .read(|conn| list_pending_topics(conn, "onnx:fast@r1#s1", 10))
        .unwrap();
    assert_eq!(pending, vec![(tpk2, "eh2".to_string())]);

    let (ready, eligible) = storage
        .read(|conn| count_vector_coverage(conn, Some("onnx:fast@r1#s1")))
        .unwrap();
    assert_eq!((ready, eligible), (1, 2));

    // Switching to schema v2 model invalidates reuse; both topics become pending.
    storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: "onnx:fast@r1#s2".into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "Fast v2".into(),
                    dim: 2,
                    schema_version: 2,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )
        })
        .unwrap();
    let active = storage.read(get_active_model).unwrap().unwrap();
    assert_eq!(active.model_id, "onnx:fast@r1#s2");

    let pending_v2 = storage
        .read(|conn| list_pending_topics(conn, "onnx:fast@r1#s2", 10))
        .unwrap();
    assert_eq!(
        pending_v2,
        vec![(tpk1, "eh1".to_string()), (tpk2, "eh2".to_string())]
    );

    storage
        .write(|conn| {
            set_active_model(conn, None)?;
            Ok(())
        })
        .unwrap();
    assert!(storage.read(get_active_model).unwrap().is_none());
}
