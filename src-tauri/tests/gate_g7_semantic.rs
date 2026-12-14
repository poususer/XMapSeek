use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use xmapseek_lib::desktop::keystore::{Keystore, MemoryKeystore};
use xmapseek_lib::dto::{
    CoverageMode, DegradedReason, ModelTier, SearchMode, SearchRequest, SemanticProvider, TopicKind,
};
use xmapseek_lib::error::{AppError, ErrorCode};
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::{search_with_options, SemanticSearchContext};
use xmapseek_lib::semantic::ollama::OllamaEmbedder;
use xmapseek_lib::semantic::onnx::{OnnxEmbedder, OnnxModelConfig, ONNX_DEFAULT_MAX_TOKENS};
use xmapseek_lib::semantic::openai::{
    restore_ordered_openai_embeddings, OpenAiEmbedResponse, OpenAiEmbedder,
};
use xmapseek_lib::semantic::{Embedder, Locality, ModelSpec, PoolingKind, Purpose};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::Storage;

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn push_varint_field(out: &mut Vec<u8>, field: u32, val: u64) {
    encode_varint((field as u64) << 3, out);
    encode_varint(val, out);
}

fn push_bytes_field(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    encode_varint(((field as u64) << 3) | 2, out);
    encode_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn build_dim_param(param: &str) -> Vec<u8> {
    let mut dim = Vec::new();
    push_bytes_field(&mut dim, 2, param.as_bytes());
    dim
}

fn build_dim_value(val: i64) -> Vec<u8> {
    let mut dim = Vec::new();
    push_varint_field(&mut dim, 1, val as u64);
    dim
}

fn build_tensor_value_info(name: &str, elem_type: i32, dims: Vec<Vec<u8>>) -> Vec<u8> {
    let mut shape = Vec::new();
    for d in dims {
        push_bytes_field(&mut shape, 1, &d);
    }
    let mut tensor_type = Vec::new();
    push_varint_field(&mut tensor_type, 1, elem_type as u64);
    push_bytes_field(&mut tensor_type, 2, &shape);
    let mut type_proto = Vec::new();
    push_bytes_field(&mut type_proto, 1, &tensor_type);
    let mut info = Vec::new();
    push_bytes_field(&mut info, 1, name.as_bytes());
    push_bytes_field(&mut info, 2, &type_proto);
    info
}

fn build_reference_onnx_4d() -> (Vec<u8>, [[f32; 4]; 6]) {
    let weights: [[f32; 4]; 6] = [
        [0.0, 0.0, 0.0, 0.0],     // 0: [PAD]
        [0.7, 0.1, 0.2, 0.0],     // 1: [CLS]
        [0.1, 0.8, 0.1, 0.0],     // 2: [SEP]
        [0.25, 0.25, 0.25, 0.25], // 3: [UNK]
        [0.2, 0.3, 0.9, 0.1],     // 4: mind
        [0.9, 0.2, 0.1, 0.4],     // 5: map
    ];
    let mut raw = Vec::new();
    for row in weights {
        for v in row {
            raw.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut weight_tensor = Vec::new();
    push_varint_field(&mut weight_tensor, 1, 6);
    push_varint_field(&mut weight_tensor, 1, 4);
    push_varint_field(&mut weight_tensor, 2, 1);
    push_bytes_field(&mut weight_tensor, 8, b"weight");
    push_bytes_field(&mut weight_tensor, 9, &raw);

    let mut attr_axis = Vec::new();
    push_bytes_field(&mut attr_axis, 1, b"axis");
    push_varint_field(&mut attr_axis, 3, 0);
    push_varint_field(&mut attr_axis, 20, 2);

    let mut gather_node = Vec::new();
    push_bytes_field(&mut gather_node, 1, b"weight");
    push_bytes_field(&mut gather_node, 1, b"input_ids");
    push_bytes_field(&mut gather_node, 2, b"last_hidden_state");
    push_bytes_field(&mut gather_node, 4, b"Gather");
    push_bytes_field(&mut gather_node, 5, &attr_axis);

    let input_ids_info = build_tensor_value_info(
        "input_ids",
        7,
        vec![build_dim_param("batch"), build_dim_param("seq")],
    );
    let mask_info = build_tensor_value_info(
        "attention_mask",
        7,
        vec![build_dim_param("batch"), build_dim_param("seq")],
    );
    let output_info = build_tensor_value_info(
        "last_hidden_state",
        1,
        vec![
            build_dim_param("batch"),
            build_dim_param("seq"),
            build_dim_value(4),
        ],
    );

    let mut graph = Vec::new();
    push_bytes_field(&mut graph, 1, &gather_node);
    push_bytes_field(&mut graph, 2, b"g7_ref");
    push_bytes_field(&mut graph, 5, &weight_tensor);
    push_bytes_field(&mut graph, 11, &input_ids_info);
    push_bytes_field(&mut graph, 11, &mask_info);
    push_bytes_field(&mut graph, 12, &output_info);

    let mut opset = Vec::new();
    push_bytes_field(&mut opset, 1, b"");
    push_varint_field(&mut opset, 2, 13);

    let mut model = Vec::new();
    push_varint_field(&mut model, 1, 7);
    push_bytes_field(&mut model, 7, &graph);
    push_bytes_field(&mut model, 8, &opset);
    (model, weights)
}

fn ref_tokenizer_bytes() -> &'static [u8] {
    br###"{
  "version": "1.0",
  "truncation": null,
  "padding": null,
  "added_tokens": [
    {"id": 0, "content": "[PAD]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true},
    {"id": 1, "content": "[CLS]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true},
    {"id": 2, "content": "[SEP]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true},
    {"id": 3, "content": "[UNK]", "single_word": false, "lstrip": false, "rstrip": false, "normalized": false, "special": true}
  ],
  "normalizer": {"type": "Lowercase"},
  "pre_tokenizer": {"type": "Whitespace"},
  "post_processor": {
    "type": "TemplateProcessing",
    "single": [
      {"SpecialToken": {"id": "[CLS]", "type_id": 0}},
      {"Sequence": {"id": "A", "type_id": 0}},
      {"SpecialToken": {"id": "[SEP]", "type_id": 0}}
    ],
    "pair": [
      {"SpecialToken": {"id": "[CLS]", "type_id": 0}},
      {"Sequence": {"id": "A", "type_id": 0}},
      {"SpecialToken": {"id": "[SEP]", "type_id": 0}},
      {"Sequence": {"id": "B", "type_id": 1}},
      {"SpecialToken": {"id": "[SEP]", "type_id": 1}}
    ],
    "special_tokens": {
      "[CLS]": {"id": "[CLS]", "ids": [1], "tokens": ["[CLS]"]},
      "[SEP]": {"id": "[SEP]", "ids": [2], "tokens": ["[SEP]"]}
    }
  },
  "decoder": null,
  "model": {
    "type": "WordPiece",
    "unk_token": "[UNK]",
    "continuing_subword_prefix": "##",
    "max_input_chars_per_word": 100,
    "vocab": {"[PAD]": 0, "[CLS]": 1, "[SEP]": 2, "[UNK]": 3, "mind": 4, "map": 5}
  }
}"###
}

fn cosine(a: &[f32], b: &[f64]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(&x, &y)| (x as f64) * y).sum();
    let na: f64 = a
        .iter()
        .map(|&x| (x as f64) * (x as f64))
        .sum::<f64>()
        .sqrt();
    let nb: f64 = b.iter().map(|&y| y * y).sum::<f64>().sqrt();
    dot / (na * nb)
}

struct SlowMockEmbedder(ModelSpec);
impl Embedder for SlowMockEmbedder {
    fn model(&self) -> &ModelSpec {
        &self.0
    }
    fn embed(&self, _purpose: Purpose, _texts: &[String]) -> Result<Vec<Vec<f32>>, AppError> {
        std::thread::sleep(Duration::from_millis(1200));
        Ok(vec![vec![1.0, 0.0]])
    }
}

#[test]
fn gate_g7_onnx_cosine_validation_and_800ms_timeout_degradation() {
    // 1. ONNX CLS & Mean cosine >= 0.999 against reference float64 vectors
    let (model_bytes, w) = build_reference_onnx_4d();
    let tok_bytes = ref_tokenizer_bytes();

    let cls_emb = OnnxEmbedder::load_from_memory(
        &model_bytes,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:g7-cls@1#s1".into(),
            tier: Some(ModelTier::Fast),
            display_name: "G7 CLS".into(),
            dim: 4,
            max_tokens: ONNX_DEFAULT_MAX_TOKENS,
            pooling: PoolingKind::Cls,
            query_prefix: String::new(),
            doc_prefix: String::new(),
            schema_version: 1,
        },
    )
    .unwrap();
    let cls_out = cls_emb.embed(Purpose::Query, &["mind map".into()]).unwrap();
    let cls_ref: Vec<f64> = w[1].iter().map(|&x| x as f64).collect();
    assert!(cosine(&cls_out[0], &cls_ref) >= 0.999);

    let mean_emb = OnnxEmbedder::load_from_memory(
        &model_bytes,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:g7-mean@1#s1".into(),
            tier: Some(ModelTier::Precise),
            display_name: "G7 Mean".into(),
            dim: 4,
            max_tokens: ONNX_DEFAULT_MAX_TOKENS,
            pooling: PoolingKind::Mean,
            query_prefix: String::new(),
            doc_prefix: String::new(),
            schema_version: 1,
        },
    )
    .unwrap();
    let mean_out = mean_emb
        .embed(Purpose::Document, &["mind map".into()])
        .unwrap();
    // Tokens for "mind map": [CLS](1), mind(4), map(5), [SEP](2)
    let mean_ref: Vec<f64> = (0..4)
        .map(|d| (w[1][d] as f64 + w[4][d] as f64 + w[5][d] as f64 + w[2][d] as f64) / 4.0)
        .collect();
    assert!(cosine(&mean_out[0], &mean_ref) >= 0.999);

    // 2. Reject dimension drift / zero / non-finite vectors (OpenAI & Ollama contracts)
    let bad_drift: OpenAiEmbedResponse =
        serde_json::from_str(r#"{"data":[{"index":0,"embedding":[1.0,0.0,0.0]}]}"#).unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(bad_drift, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );
    let bad_zero: OpenAiEmbedResponse =
        serde_json::from_str(r#"{"data":[{"index":0,"embedding":[0.0,0.0]}]}"#).unwrap();
    assert_eq!(
        restore_ordered_openai_embeddings(bad_zero, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );
    let bad_nonfinite = OpenAiEmbedResponse {
        data: vec![xmapseek_lib::semantic::openai::OpenAiEmbedItem {
            index: 0,
            embedding: vec![f32::INFINITY, 1.0],
        }],
    };
    assert_eq!(
        restore_ordered_openai_embeddings(bad_nonfinite, 1, Some(2))
            .unwrap_err()
            .code,
        ErrorCode::ProviderError
    );

    // 3. [LOCAL STUB] Ollama + OpenAI local loopback roundtrip checks
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stub_thread = thread::spawn(move || {
        for expected in ["ollama", "openai"] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            let body = if expected == "ollama" {
                assert!(req.contains("/api/embed"));
                r#"{"embeddings":[[0.6,0.8]]}"#
            } else {
                assert!(req.contains("/v1/embeddings"));
                r#"{"data":[{"index":0,"embedding":[0.8,0.6]}]}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });

    let ollama =
        OllamaEmbedder::from_raw(Some(&format!("http://{addr}")), "nomic-embed-text", Some(2))
            .unwrap();
    let ol_vec = ollama.embed(Purpose::Query, &["test".into()]).unwrap();
    assert!((ol_vec[0][0] - 0.6).abs() < 1e-5);

    let ks = Arc::new(MemoryKeystore::new());
    ks.set_api_key("stub-openai-key").unwrap();
    let openai = OpenAiEmbedder::from_raw(
        Some(&format!("http://{addr}/v1")),
        "text-embedding-3-small",
        true,
        Some(2),
        ks,
    )
    .unwrap();
    let oa_vec = openai.embed(Purpose::Query, &["test".into()]).unwrap();
    assert!((oa_vec[0][0] - 0.8).abs() < 1e-5);
    stub_thread.join().unwrap();

    // 4. 800ms timeout budget returns lexical results with degraded.reason = Timeout
    let storage = Storage::open_in_memory().unwrap();
    let dir_id = storage
        .write(|conn| Ok(insert_or_get_directory(conn, "C:/G7Timeout", None)?.id))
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
                title: "思维导图检索".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
        }],
    };
    let flat = flatten_parsed_file("g7", &parsed, &ParserLimits::default()).unwrap();
    apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id,
            rel_path: "g7.xmind".into(),
            rel_key: "g7.xmind".into(),
            subdir: String::new(),
            file_name: "g7.xmind".into(),
            file_stem: "g7".into(),
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("hg7".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat,
    )
    .unwrap();

    let slow_ctx = SemanticSearchContext {
        embedder: Some(Arc::new(SlowMockEmbedder(ModelSpec {
            model_id: "onnx:slow@1#s1".into(),
            provider: SemanticProvider::Onnx,
            tier: None,
            display_name: "Slow".into(),
            dim: 2,
            max_tokens: 128,
            locality: Locality::LocalOnnx,
            schema_version: 1,
        }))),
        unavailable_reason: None,
        query_gate: None,
        budget: Duration::from_millis(800),
    };

    let t0 = Instant::now();
    let resp = search_with_options(
        &storage,
        &SearchRequest {
            query: "导图".into(),
            mode: SearchMode::Hybrid,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
        SearchCancellation::noop_token(),
        false,
        Some(&slow_ctx),
    )
    .unwrap();
    assert!(t0.elapsed() < Duration::from_millis(1050));
    assert_eq!(resp.total, 1);
    assert_eq!(resp.coverage.mode, CoverageMode::Lexical);
    assert_eq!(resp.degraded.unwrap().reason, DegradedReason::Timeout);
}

#[test]
#[ignore = "G7 live ONNX/Ollama/OpenAI verification when local model files or live services are present"]
fn gate_g7_live_models_when_available() {
    let cached_fast = std::path::Path::new("target/spike_cache/fast");
    if cached_fast.join("model.onnx").is_file() && cached_fast.join("tokenizer.json").is_file() {
        let embedder = OnnxEmbedder::load_from_dir(
            cached_fast,
            OnnxModelConfig {
                model_id: "onnx:bge-small-zh-v1.5@live#s1".into(),
                tier: Some(ModelTier::Fast),
                display_name: "BGE Small ZH v1.5".into(),
                dim: 512,
                max_tokens: ONNX_DEFAULT_MAX_TOKENS,
                pooling: PoolingKind::Cls,
                query_prefix: "为这个句子生成表示以用于检索相关文章：".into(),
                doc_prefix: String::new(),
                schema_version: 1,
            },
        )
        .expect("Live bge-small-zh-v1.5 must load");

        let q = embedder
            .embed(Purpose::Query, &["如何构建项目风险控制矩阵".to_string()])
            .unwrap();
        let d = embedder
            .embed(
                Purpose::Document,
                &[
                    "项目管理中的风险识别、评估与应对策略清单".to_string(),
                    "周末郊游露营装备采购清单".to_string(),
                ],
            )
            .unwrap();
        let sim_pos: f32 = q[0].iter().zip(&d[0]).map(|(a, b)| a * b).sum();
        let sim_neg: f32 = q[0].iter().zip(&d[1]).map(|(a, b)| a * b).sum();
        println!("[G7 Live ONNX bge-small-zh-v1.5] sim_pos={sim_pos:.4}, sim_neg={sim_neg:.4}");
        assert!(sim_pos > sim_neg + 0.1);
    } else {
        println!("[G7 Live ONNX] SKIPPED (no cached fast model at target/spike_cache/fast)");
    }

    if let Ok(model) = std::env::var("XMS_LIVE_OLLAMA_MODEL") {
        let base = std::env::var("XMS_LIVE_OLLAMA_URL").ok();
        let ol = OllamaEmbedder::from_raw(base.as_deref(), &model, None).unwrap();
        let res = ol.test_connection();
        println!("[G7 Live Ollama] {res:?}");
        assert!(res.ok);
    } else {
        println!("[G7 Live Ollama] SKIPPED (set XMS_LIVE_OLLAMA_MODEL to run)");
    }

    if let (Ok(base), Ok(model), Ok(key)) = (
        std::env::var("XMS_LIVE_OPENAI_URL"),
        std::env::var("XMS_LIVE_OPENAI_MODEL"),
        std::env::var("XMS_LIVE_OPENAI_KEY"),
    ) {
        let ks = Arc::new(MemoryKeystore::new());
        ks.set_api_key(&key).unwrap();
        let oa = OpenAiEmbedder::from_raw(Some(&base), &model, true, None, ks).unwrap();
        let res = oa.test_connection();
        println!("[G7 Live OpenAI] ok={} dim={:?}", res.ok, res.dim);
        assert!(res.ok);
    } else {
        println!("[G7 Live OpenAI] SKIPPED (set XMS_LIVE_OPENAI_URL/MODEL/KEY to run)");
    }
}
