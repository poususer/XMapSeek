mod fixtures;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use serde::Deserialize;
use xmapseek_lib::dto::{
    ExclusionKind, ModelTier, PathFilter, SearchMode, SearchRequest, SemanticConfig,
    SemanticProvider,
};
use xmapseek_lib::error::AppError;
use xmapseek_lib::library::exclusion::{add_directory_checked, add_exclusion};
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::{
    search, search_with_options, SemanticSearchContext, DEFAULT_SEMANTIC_BUDGET,
};
use xmapseek_lib::semantic::onnx::{OnnxEmbedder, OnnxModelConfig, ONNX_DEFAULT_MAX_TOKENS};
use xmapseek_lib::semantic::vector::{
    fetch_pending_embed_topics, write_embeddings_batch_if_fresh, VectorWriteItem,
};
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, PoolingKind, Purpose};
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::Storage;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvalScope {
    subdir: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvalCase {
    case_id: String,
    #[allow(dead_code)]
    fixture_id: String,
    query: String,
    scope: Option<EvalScope>,
    relevant_node_ids: Vec<String>,
    forbidden_node_ids: Vec<String>,
    category: String,
}

struct EvalSemanticStub {
    spec: ModelSpec,
    calls: std::sync::atomic::AtomicUsize,
}

impl EvalSemanticStub {
    fn new(model_id: &str) -> Self {
        Self {
            spec: ModelSpec {
                model_id: model_id.into(),
                provider: SemanticProvider::Onnx,
                tier: Some(ModelTier::Fast),
                display_name: "Eval-Stub".into(),
                dim: 4,
                max_tokens: 128,
                locality: Locality::LocalOnnx,
                schema_version: 1,
            },
            calls: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Embedder for EvalSemanticStub {
    fn model(&self) -> &ModelSpec {
        &self.spec
    }

    fn embed(&self, _purpose: Purpose, texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(texts
            .iter()
            .map(|t| {
                // Semantic cluster 1: troubleshooting / debugging (zero literal overlap)
                if t.contains("故障排查") || t.contains("异常定位") || t.contains("根因分析")
                {
                    vec![1.0, 0.0, 0.0, 0.0]
                // Semantic cluster 2: architecture / topology (zero literal overlap)
                } else if t.contains("结构蓝图") || t.contains("模块化拓扑") {
                    vec![0.0, 1.0, 0.0, 0.0]
                } else if t.contains("预算") {
                    vec![0.0, 0.0, 1.0, 0.0]
                } else {
                    vec![0.0, 0.0, 0.0, 1.0]
                }
            })
            .collect())
    }
}

struct FailingEvalEmbedder(ModelSpec);
impl Embedder for FailingEvalEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.0
    }
    fn embed(&self, _purpose: Purpose, _texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        Err(AppError::new(
            xmapseek_lib::error::ErrorCode::ProviderError,
            "Simulated provider failure",
        ))
    }
}

fn load_eval_cases() -> Vec<EvalCase> {
    let raw_path = std::env::var("XMS_EVAL_SET")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tests/eval/cases.jsonl"));
    let resolved = if raw_path.is_file() {
        raw_path
    } else if let Ok(stripped) = raw_path.strip_prefix("src-tauri") {
        if stripped.is_file() {
            stripped.to_path_buf()
        } else {
            PathBuf::from("..").join(&raw_path)
        }
    } else {
        PathBuf::from("..").join(&raw_path)
    };
    let raw = std::fs::read_to_string(&resolved).expect("Failed to read eval JSONL");
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<EvalCase>(l).expect("Invalid eval JSONL row"))
        .collect()
}

fn build_eval_corpus(storage: &Storage, root: &std::path::Path) -> (i64, i64) {
    let dir_main = root.join("main_dir");
    let dir_extra = root.join("extra_dir");
    std::fs::create_dir_all(&dir_main).unwrap();
    std::fs::create_dir_all(&dir_extra).unwrap();

    write_xmind_file(
        &dir_main.join("alpha/engineering.xmind"),
        &[(
            "s1",
            "技术地图",
            FixtureTopic::with_children(
                "root_eng",
                "研发体系",
                "",
                vec![],
                vec![
                    FixtureTopic::simple("n_swdt", "思维导图"),
                    FixtureTopic::with_children(
                        "n_lex",
                        "中文检索",
                        "支持多音字与模糊查询",
                        vec![],
                        vec![],
                    ),
                    FixtureTopic::simple("n_fastapi", "FastAPI 服务"),
                    FixtureTopic::simple("n_cq", "重庆分部"),
                    FixtureTopic::with_children(
                        "n_parent_a",
                        "相同父节点",
                        "",
                        vec![],
                        vec![FixtureTopic::simple("n_dup_a", "阶段验收")],
                    ),
                    FixtureTopic::with_children(
                        "n_parent_b",
                        "相同父节点",
                        "",
                        vec![],
                        vec![FixtureTopic::simple("n_dup_b", "上线验收")],
                    ),
                    // Zero-lexical-overlap semantic targets:
                    FixtureTopic::with_children(
                        "n_syn_debug",
                        "异常定位与根因分析",
                        "复盘日志与调用链追踪",
                        vec![],
                        vec![],
                    ),
                    FixtureTopic::with_children(
                        "n_syn_arch",
                        "模块化拓扑设计",
                        "分层解耦与接口契约",
                        vec![],
                        vec![],
                    ),
                ],
            ),
        )],
    );

    write_xmind_file(
        &dir_main.join("secret/hidden.xmind"),
        &[(
            "s_sec",
            "机密",
            FixtureTopic::simple("n_excluded", "思维导图中文检索预算故障排查方法"),
        )],
    );

    write_xmind_file(
        &dir_extra.join("finance/q4.xmind"),
        &[(
            "s_fin",
            "财务",
            FixtureTopic::simple("n_budget", "年度研发预算分配"),
        )],
    );

    let d1 = storage
        .write(|conn| Ok(add_directory_checked(conn, dir_main.to_str().unwrap(), Some("Main"))?.0))
        .unwrap();
    let d2 = storage
        .write(|conn| {
            Ok(add_directory_checked(conn, dir_extra.to_str().unwrap(), Some("Extra"))?.0)
        })
        .unwrap();

    scan_directory(storage, d1.id, &ScannerConfig::default(), None).unwrap();
    scan_directory(storage, d2.id, &ScannerConfig::default(), None).unwrap();
    storage
        .write(|conn| {
            add_exclusion(conn, d1.id, ExclusionKind::Dir, "secret")?;
            Ok(())
        })
        .unwrap();

    (d1.id, d2.id)
}

#[derive(Default)]
struct EvalMetrics {
    recall_at_10: f64,
    mrr_at_10: f64,
    p95_ms: u64,
    forbidden_hits: usize,
}

fn evaluate_suite(
    storage: &Storage,
    cases: &[EvalCase],
    dir_extra_id: i64,
    mode: SearchMode,
    sem_ctx: Option<&SemanticSearchContext>,
) -> (EvalMetrics, HashMap<String, Vec<String>>) {
    let mut latencies = Vec::with_capacity(cases.len());
    let mut recall_sum = 0.0;
    let mut mrr_sum = 0.0;
    let mut forbidden_hits = 0usize;
    let mut order_by_case = HashMap::new();

    for c in cases {
        let path_filters = c.scope.as_ref().and_then(|s| {
            s.subdir.as_ref().map(|sub| {
                vec![PathFilter {
                    dir_id: dir_extra_id,
                    subdir: Some(sub.clone()),
                }]
            })
        });
        let req = SearchRequest {
            query: c.query.clone(),
            mode,
            limit: Some(10),
            offset: Some(0),
            path_filters,
            file_id: None,
            request_id: None,
        };

        let t0 = Instant::now();
        let resp = if let Some(ctx) = sem_ctx {
            search_with_options(
                storage,
                &req,
                SearchCancellation::noop_token(),
                false,
                Some(ctx),
            )
            .unwrap()
        } else {
            search(storage, &req, None).unwrap()
        };
        latencies.push(t0.elapsed().as_millis() as u64);

        let hit_ids: Vec<String> = resp.hits.iter().map(|h| h.topic_id.clone()).collect();
        let forbidden: HashSet<&str> = c.forbidden_node_ids.iter().map(String::as_str).collect();
        for hid in &hit_ids {
            if forbidden.contains(hid.as_str()) {
                forbidden_hits += 1;
            }
        }

        let relevant: HashSet<&str> = c.relevant_node_ids.iter().map(String::as_str).collect();
        let found_rel = hit_ids
            .iter()
            .filter(|id| relevant.contains(id.as_str()))
            .count();
        let recall = if relevant.is_empty() {
            1.0
        } else {
            (found_rel as f64) / (relevant.len() as f64)
        };
        let rr = hit_ids
            .iter()
            .position(|id| relevant.contains(id.as_str()))
            .map(|idx| 1.0 / ((idx + 1) as f64))
            .unwrap_or(0.0);

        recall_sum += recall;
        mrr_sum += rr;
        order_by_case.insert(c.case_id.clone(), hit_ids);
    }

    latencies.sort_unstable();
    let p95_idx = ((latencies.len() as f64) * 0.95).ceil() as usize;
    let p95_ms = latencies
        .get(
            p95_idx
                .saturating_sub(1)
                .min(latencies.len().saturating_sub(1)),
        )
        .copied()
        .unwrap_or(0);

    let count = cases.len().max(1) as f64;
    (
        EvalMetrics {
            recall_at_10: recall_sum / count,
            mrr_at_10: mrr_sum / count,
            p95_ms,
            forbidden_hits,
        },
        order_by_case,
    )
}

#[test]
fn eval_harness_runs_baseline_hybrid_and_degraded_checks() {
    let ws = temp_workspace("xms_eval");
    let storage = Storage::open(&ws.join("eval.db")).unwrap();
    let (_d1, d2) = build_eval_corpus(&storage, &ws);
    let cases = load_eval_cases();
    assert!(!cases.is_empty());

    // 1. Lexical baseline
    let lexical_cases: Vec<&EvalCase> = cases
        .iter()
        .filter(|c| c.category != "semantic_synonym")
        .collect();
    let (lex_metrics, lex_orders) = evaluate_suite(&storage, &cases, d2, SearchMode::Lexical, None);
    println!(
        "[Eval Lexical] Recall@10={:.3}, MRR@10={:.3}, p95={}ms, forbidden={}",
        lex_metrics.recall_at_10,
        lex_metrics.mrr_at_10,
        lex_metrics.p95_ms,
        lex_metrics.forbidden_hits
    );
    assert_eq!(lex_metrics.forbidden_hits, 0);
    for c in &lexical_cases {
        let hits = &lex_orders[&c.case_id];
        for rel in &c.relevant_node_ids {
            assert!(
                hits.contains(rel),
                "Lexical case {} missed relevant node {rel}; got {:?}",
                c.case_id,
                hits
            );
        }
    }

    // 2. Hybrid with deterministic semantic stub (plus real cached ONNX if available!)
    let model_id = "onnx:eval-stub@1#s1";
    storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "Eval Stub".into(),
                    dim: 4,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )
        })
        .unwrap();

    let stub_emb = Arc::new(EvalSemanticStub::new(model_id));
    let pending = storage
        .read(|conn| fetch_pending_embed_topics(conn, model_id, 500))
        .unwrap();
    let texts: Vec<String> = pending.iter().map(|p| p.embed_text.clone()).collect();
    let vecs = stub_emb.embed(Purpose::Document, &texts).unwrap();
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

    let sem_ctx = SemanticSearchContext {
        embedder: Some(stub_emb.clone()),
        unavailable_reason: None,
        query_gate: None,
        budget: DEFAULT_SEMANTIC_BUDGET,
    };
    let (hyb_metrics, hyb_orders) =
        evaluate_suite(&storage, &cases, d2, SearchMode::Hybrid, Some(&sem_ctx));
    println!(
        "[Eval Hybrid-Stub] Recall@10={:.3}, MRR@10={:.3}, p95={}ms, forbidden={}, embed_calls={}",
        hyb_metrics.recall_at_10,
        hyb_metrics.mrr_at_10,
        hyb_metrics.p95_ms,
        hyb_metrics.forbidden_hits,
        stub_emb.calls.load(std::sync::atomic::Ordering::SeqCst)
    );
    assert_eq!(hyb_metrics.forbidden_hits, 0);
    assert!(hyb_metrics.recall_at_10 >= 0.999);
    for c in cases.iter().filter(|c| c.category == "semantic_synonym") {
        let hits = &hyb_orders[&c.case_id];
        assert!(
            c.relevant_node_ids.iter().any(|r| hits.contains(r)),
            "Hybrid failed synonym case {}: got {:?}",
            c.case_id,
            hits
        );
    }

    // 3. Semantic-off / provider-error fallback must match lexical baseline order identically
    let off_ctx = SemanticSearchContext {
        embedder: None,
        unavailable_reason: Some(xmapseek_lib::dto::DegradedReason::SemanticOff),
        query_gate: None,
        budget: Duration::from_millis(800),
    };
    let (_, off_orders) = evaluate_suite(&storage, &cases, d2, SearchMode::Hybrid, Some(&off_ctx));
    assert_eq!(off_orders, lex_orders);

    let err_ctx = SemanticSearchContext {
        embedder: Some(Arc::new(FailingEvalEmbedder(ModelSpec {
            model_id: "onnx:fail@1#s1".into(),
            provider: SemanticProvider::Onnx,
            tier: None,
            display_name: "Fail".into(),
            dim: 4,
            max_tokens: 128,
            locality: Locality::LocalOnnx,
            schema_version: 1,
        }))),
        unavailable_reason: None,
        query_gate: None,
        budget: Duration::from_millis(800),
    };
    let (_, err_orders) = evaluate_suite(&storage, &cases, d2, SearchMode::Hybrid, Some(&err_ctx));
    assert_eq!(err_orders, lex_orders);

    // 4. Optional live real ONNX check if cached at target/spike_cache/fast
    let cached_fast = std::path::Path::new("target/spike_cache/fast");
    if cached_fast.join("model.onnx").is_file() && cached_fast.join("tokenizer.json").is_file() {
        let real_id = "onnx:bge-small-zh-v1.5@eval#s1";
        let real_emb = Arc::new(
            OnnxEmbedder::load_from_dir(
                cached_fast,
                OnnxModelConfig {
                    model_id: real_id.into(),
                    tier: Some(ModelTier::Fast),
                    display_name: "BGE Small ZH".into(),
                    dim: 512,
                    max_tokens: ONNX_DEFAULT_MAX_TOKENS,
                    pooling: PoolingKind::Cls,
                    query_prefix: "为这个句子生成表示以用于检索相关文章：".into(),
                    doc_prefix: String::new(),
                    schema_version: 1,
                },
            )
            .unwrap(),
        );
        storage
            .write(|conn| {
                upsert_model(
                    conn,
                    &UpsertModelInput {
                        model_id: real_id.into(),
                        kind: "onnx".into(),
                        tier: Some("fast".into()),
                        display_name: "BGE Small ZH".into(),
                        dim: 512,
                        schema_version: 1,
                        config_json: "{}".into(),
                        is_active: true,
                    },
                )
            })
            .unwrap();
        let pending_real = storage
            .read(|conn| fetch_pending_embed_topics(conn, real_id, 500))
            .unwrap();
        let real_texts: Vec<String> = pending_real.iter().map(|p| p.embed_text.clone()).collect();
        let real_vecs = real_emb.embed(Purpose::Document, &real_texts).unwrap();
        let real_items: Vec<VectorWriteItem> = pending_real
            .into_iter()
            .zip(real_vecs)
            .map(|(p, vec)| VectorWriteItem {
                topic_pk: p.topic_pk,
                embed_hash: p.embed_hash,
                vec,
            })
            .collect();
        write_embeddings_batch_if_fresh(&storage, real_id, &real_items).unwrap();

        let real_ctx = SemanticSearchContext {
            embedder: Some(real_emb),
            unavailable_reason: None,
            query_gate: None,
            budget: DEFAULT_SEMANTIC_BUDGET,
        };
        let (real_metrics, real_orders) =
            evaluate_suite(&storage, &cases, d2, SearchMode::Hybrid, Some(&real_ctx));
        println!(
            "[Eval Hybrid-RealONNX bge-small-zh-v1.5] Recall@10={:.3}, MRR@10={:.3}, p95={}ms, forbidden={}",
            real_metrics.recall_at_10, real_metrics.mrr_at_10, real_metrics.p95_ms, real_metrics.forbidden_hits
        );
        assert_eq!(real_metrics.forbidden_hits, 0);
        for c in cases.iter().filter(|c| c.category == "semantic_synonym") {
            let hits = &real_orders[&c.case_id];
            assert!(
                c.relevant_node_ids.iter().any(|r| hits.contains(r)),
                "Real ONNX hybrid failed synonym case {}: got {:?}",
                c.case_id,
                hits
            );
        }
    }

    let _ = SemanticConfig {
        provider: SemanticProvider::Off,
        onnx_tier: None,
        base_url: None,
        model: None,
        cloud_consent: None,
    };
    let _ = std::fs::remove_dir_all(&ws);
}
