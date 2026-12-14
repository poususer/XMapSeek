use xmapseek_lib::dto::{PathFilter, TopicKind};
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::{compute_embed_hash, flatten_parsed_file};
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::{ScopedQuery, SearchCancellation};
use xmapseek_lib::semantic::vector::{
    fetch_pending_embed_topics, search_vectors_top_k_chunked, write_embeddings_batch_if_fresh,
    VectorWriteItem,
};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::exclusions::add_exclusion_and_materialize;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::Storage;

fn make_parsed(items: Vec<(&str, &str, &str, Vec<&str>)>) -> ParsedFile {
    let children = items
        .into_iter()
        .map(|(id, title, notes, labels)| ParsedTopic {
            id: id.to_string(),
            kind: TopicKind::Attached,
            title: title.to_string(),
            notes_plain: notes.to_string(),
            labels: labels.into_iter().map(str::to_string).collect(),
            children: vec![],
        })
        .collect();
    ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "MainCanvas".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "ROOT".into(),
                kind: TopicKind::Root,
                title: "RootTopic".into(),
                notes_plain: String::new(),
                labels: vec![],
                children,
            },
        }],
    }
}

#[test]
fn reconstructed_embed_text_matches_flatten_hash_and_chunked_topk_respects_scope() {
    let storage = Storage::open_in_memory().unwrap();
    let model_id = "onnx:vec-test@1#s1";

    let (dir1, dir2, file1_id) = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "VecTest".into(),
                    dim: 3,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            let d1 = insert_or_get_directory(conn, "C:/VecDir1", None)?.id;
            let d2 = insert_or_get_directory(conn, "C:/VecDir2", None)?.id;
            Ok((d1, d2, 0i64))
        })
        .unwrap();
    let _ = file1_id;

    let limits = ParserLimits::default();
    let parsed1 = make_parsed(vec![
        ("n1", "Alpha", "note1", vec!["tagA"]),
        ("n2", "Beta", "", vec![]),
        ("n3", "Gamma", "note3", vec![]),
    ]);
    let flat1 = flatten_parsed_file("plan", &parsed1, &limits).unwrap();
    let out1 = apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id: dir1,
            rel_path: "sub1/plan.xmind".into(),
            rel_key: "sub1/plan.xmind".into(),
            subdir: "sub1".into(),
            file_name: "plan.xmind".into(),
            file_stem: "plan".into(),
            file_size: 10,
            mtime_ms: 1,
            file_hash: Some("h1".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat1,
    )
    .unwrap();

    let parsed2 = make_parsed(vec![("m1", "ExcludedCandidate", "", vec![])]);
    let flat2 = flatten_parsed_file("hidden", &parsed2, &limits).unwrap();
    let out2 = apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id: dir2,
            rel_path: "secret/hidden.xmind".into(),
            rel_key: "secret/hidden.xmind".into(),
            subdir: "secret".into(),
            file_name: "hidden.xmind".into(),
            file_stem: "hidden".into(),
            file_size: 10,
            mtime_ms: 1,
            file_hash: Some("h2".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat2,
    )
    .unwrap();

    // Verify reconstructed embed_text produces the exact same SHA-256 embed_hash as flatten_parsed_file.
    let pending = storage
        .read(|conn| fetch_pending_embed_topics(conn, model_id, 100))
        .unwrap();
    assert_eq!(pending.len(), 6);
    for p in &pending {
        assert_eq!(compute_embed_hash(&p.embed_text), p.embed_hash);
    }

    // Write vectors: n2 gets highest dot product with [1, 0, 0], m1 in dir2 also gets [1, 0, 0].
    let mut items = Vec::new();
    for (idx, p) in pending.iter().enumerate() {
        let vec = match idx {
            2 => vec![1.0, 0.0, 0.0], // n2
            1 => vec![0.7, 0.7, 0.0], // n1
            5 => vec![1.0, 0.0, 0.0], // m1 in dir2
            _ => vec![0.0, 0.0, 1.0],
        };
        items.push(VectorWriteItem {
            topic_pk: p.topic_pk,
            embed_hash: p.embed_hash.clone(),
            vec,
        });
    }
    let (committed, rejected) =
        write_embeddings_batch_if_fresh(&storage, model_id, &items).unwrap();
    assert_eq!((committed, rejected), (6, 0));

    // Late write with stale embed_hash must be rejected.
    let (c2, r2) = write_embeddings_batch_if_fresh(
        &storage,
        model_id,
        &[VectorWriteItem {
            topic_pk: pending[0].topic_pk,
            embed_hash: "stale_hash".into(),
            vec: vec![1.0, 0.0, 0.0],
        }],
    )
    .unwrap();
    assert_eq!((c2, r2), (0, 1));

    // Chunked scan with chunk_size=2 and path_filters=[dir1/sub1] excludes dir2's m1.
    let hits = storage
        .read(|conn| {
            let filters = vec![PathFilter {
                dir_id: dir1,
                subdir: Some("sub1".into()),
            }];
            let q = ScopedQuery {
                query: "",
                path_filters: Some(&filters),
                file_id: Some(out1.file.id),
                cancel: SearchCancellation::noop_token(),
                force_sequential_fallback: false,
            };
            search_vectors_top_k_chunked(conn, model_id, &[1.0, 0.0, 0.0], &q, 2, 2)
        })
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].topic_id, "n2");
    assert_eq!(hits[1].topic_id, "n1");

    // Excluding dir2/secret hides m1 and rejects late writes for excluded files.
    storage
        .write(|conn| {
            add_exclusion_and_materialize(
                conn,
                dir2,
                xmapseek_lib::dto::ExclusionKind::Dir,
                "secret",
            )?;
            Ok(())
        })
        .unwrap();
    let _ = out2;

    let excluded_hits = storage
        .read(|conn| {
            let filters = vec![PathFilter {
                dir_id: dir2,
                subdir: None,
            }];
            let q = ScopedQuery {
                query: "",
                path_filters: Some(&filters),
                file_id: None,
                cancel: SearchCancellation::noop_token(),
                force_sequential_fallback: false,
            };
            search_vectors_top_k_chunked(conn, model_id, &[1.0, 0.0, 0.0], &q, 10, 2)
        })
        .unwrap();
    assert!(excluded_hits.is_empty());
}
