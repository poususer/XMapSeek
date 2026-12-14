use std::sync::Arc;
use std::time::{Duration, Instant};

use xmapseek_lib::dto::{
    CoverageMode, DegradedReason, MatchBy, SearchMode, SearchRequest, SemanticProvider, TopicKind,
};
use xmapseek_lib::error::AppError;
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::fusion::{fuse_rrf, RRF_CHANNEL_TOP_N};
use xmapseek_lib::search::retriever::{RankedNode, SearchCancellation};
use xmapseek_lib::search::service::{search_with_options, SemanticSearchContext};
use xmapseek_lib::semantic::vector::{
    fetch_pending_embed_topics, write_embeddings_batch_if_fresh, VectorWriteItem,
};
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, Purpose};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::Storage;

struct ConceptEmbedder {
    spec: ModelSpec,
    delay: Duration,
}

impl ConceptEmbedder {
    fn new(model_id: &str, delay: Duration) -> Self {
        Self {
            spec: ModelSpec {
                model_id: model_id.into(),
                provider: SemanticProvider::Onnx,
                tier: None,
                display_name: "Concept".into(),
                dim: 3,
                max_tokens: 128,
                locality: Locality::LocalOnnx,
                schema_version: 1,
            },
            delay,
        }
    }
}

impl Embedder for ConceptEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        Ok(texts
            .iter()
            .map(|t| {
                // Map "架构设计" / "系统蓝图" -> same semantic direction [1, 0, 0] with zero literal overlap!
                if t.contains("架构") || t.contains("蓝图") {
                    vec![1.0, 0.0, 0.0]
                } else if t.contains("财务") || t.contains("预算") {
                    vec![0.0, 1.0, 0.0]
                } else {
                    vec![0.0, 0.0, 1.0]
                }
            })
            .collect())
    }
}

fn dummy_node(pk: i64, match_kind: MatchBy) -> RankedNode {
    RankedNode {
        topic_pk: pk,
        file_id: 1,
        dir_id: 1,
        file_name: "f.xmind".into(),
        rel_path: "f.xmind".into(),
        file_stale: false,
        topic_id: format!("t{pk}"),
        title: format!("Title {pk}"),
        title_ranges: vec![],
        snippet: String::new(),
        labels: vec![],
        sheet_title: "S1".into(),
        breadcrumb: vec![],
        depth: 1,
        matched_by: vec![match_kind],
        score: 1.0,
        rank: 1,
    }
}

#[test]
fn rrf_fusion_applies_k60_and_deterministic_tie_breaks() {
    // Node 10: lex rank 1, no sem -> 1/61
    // Node 20: no lex, sem rank 1 -> 1/61 (ties with Node 10, lex beats sem!)
    // Node 30: lex rank 2, sem rank 2 -> 2/62 (wins overall!)
    let lex = vec![
        dummy_node(10, MatchBy::Substring),
        dummy_node(30, MatchBy::Notes),
    ];
    let sem = vec![
        dummy_node(20, MatchBy::Semantic),
        dummy_node(30, MatchBy::Semantic),
    ];

    let fused = fuse_rrf(lex, sem, RRF_CHANNEL_TOP_N);
    let pks: Vec<i64> = fused.iter().map(|n| n.topic_pk).collect();
    assert_eq!(pks, vec![30, 10, 20]);
    assert!(fused[0].matched_by.contains(&MatchBy::Notes));
    assert!(fused[0].matched_by.contains(&MatchBy::Semantic));
    assert!((fused[0].score - (2.0 / 62.0)).abs() < 1e-12);
}

#[test]
fn hybrid_recalls_synonym_without_lexical_overlap_and_degrades_on_800ms_timeout() {
    let storage = Storage::open_in_memory().unwrap();
    let model_id = "onnx:concept@1#s1";
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "Concept".into(),
                    dim: 3,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/Hybrid", None)?.id)
        })
        .unwrap();

    let parsed = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "ROOT".into(),
                kind: TopicKind::Root,
                title: "项目汇总".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![
                    ParsedTopic {
                        id: "synonym".into(),
                        kind: TopicKind::Attached,
                        title: "系统蓝图规划".into(),
                        notes_plain: "模块划分与边界".into(),
                        labels: vec![],
                        children: vec![],
                    },
                    ParsedTopic {
                        id: "unrelated".into(),
                        kind: TopicKind::Attached,
                        title: "季度财务预算".into(),
                        notes_plain: String::new(),
                        labels: vec![],
                        children: vec![],
                    },
                ],
            },
        }],
    };
    let flat = flatten_parsed_file("notes", &parsed, &ParserLimits::default()).unwrap();
    apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id,
            rel_path: "notes.xmind".into(),
            rel_key: "notes.xmind".into(),
            subdir: String::new(),
            file_name: "notes.xmind".into(),
            file_stem: "notes".into(),
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("hh".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat,
    )
    .unwrap();

    let fast_emb = Arc::new(ConceptEmbedder::new(model_id, Duration::ZERO));
    let pending = storage
        .read(|conn| fetch_pending_embed_topics(conn, model_id, 100))
        .unwrap();
    let texts: Vec<String> = pending.iter().map(|p| p.embed_text.clone()).collect();
    let vecs = fast_emb.embed(Purpose::Document, &texts).unwrap();
    let items: Vec<VectorWriteItem> = pending
        .into_iter()
        .zip(vecs)
        .map(|(p, vec)| VectorWriteItem {
            topic_pk: p.topic_pk,
            embed_hash: p.embed_hash,
            vec,
        })
        .collect();
    write_embeddings_batch_if_fresh(&storage, model_id, &items).unwrap();

    let req = SearchRequest {
        query: "架构".into(), // Zero literal overlap with "系统蓝图规划"
        mode: SearchMode::Hybrid,
        limit: Some(10),
        offset: Some(0),
        path_filters: None,
        file_id: None,
        request_id: None,
    };

    // Hybrid recalls "synonym" via semantic channel.
    let sem_ctx = SemanticSearchContext {
        embedder: Some(fast_emb),
        unavailable_reason: None,
        query_gate: None,
        budget: Duration::from_millis(800),
    };
    let resp = search_with_options(
        &storage,
        &req,
        SearchCancellation::noop_token(),
        false,
        Some(&sem_ctx),
    )
    .unwrap();
    assert_eq!(resp.coverage.mode, CoverageMode::Hybrid);
    assert_eq!(resp.coverage.vector_ready, 3);
    assert_eq!(resp.coverage.eligible, 3);
    assert!(resp.degraded.is_none());
    assert_eq!(resp.hits[0].topic_id, "synonym");
    assert!(resp.hits[0].matched_by.contains(&MatchBy::Semantic));

    // Timeout budget (800ms): embedder sleeps 1200ms -> returns lexical fallback around 800ms with degraded=Timeout.
    let slow_emb = Arc::new(ConceptEmbedder::new(model_id, Duration::from_millis(1200)));
    let slow_ctx = SemanticSearchContext {
        embedder: Some(slow_emb),
        unavailable_reason: None,
        query_gate: None,
        budget: Duration::from_millis(800),
    };
    let t0 = Instant::now();
    let timeout_resp = search_with_options(
        &storage,
        &req,
        xmapseek_lib::search::retriever::SearchCancellation::noop_token(),
        false,
        Some(&slow_ctx),
    )
    .unwrap();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(1050),
        "Expected 800ms budget timeout, took {:?}",
        elapsed
    );
    assert_eq!(timeout_resp.coverage.mode, CoverageMode::Lexical);
    assert_eq!(
        timeout_resp.degraded.unwrap().reason,
        DegradedReason::Timeout
    );
}
