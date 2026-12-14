use xmapseek_lib::dto::ModelTier;
use xmapseek_lib::semantic::manifest::ModelManifest;
use xmapseek_lib::semantic::onnx::{OnnxEmbedder, OnnxModelConfig, ONNX_DEFAULT_MAX_TOKENS};
use xmapseek_lib::semantic::{Embedder, PoolingKind, Purpose};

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

fn build_gather_onnx_4d(with_token_type_ids: bool) -> Vec<u8> {
    let weights: [[f32; 4]; 8] = [
        [0.0, 0.0, 0.0, 0.0],     // 0: [PAD]
        [1.0, 0.0, 0.0, 0.0],     // 1: [CLS]
        [0.0, 1.0, 0.0, 0.0],     // 2: [SEP]
        [0.25, 0.25, 0.25, 0.25], // 3: [UNK]
        [0.0, 0.0, 1.0, 0.0],     // 4: query:
        [0.0, 0.0, 0.0, 1.0],     // 5: passage:
        [0.6, 0.8, 0.0, 0.0],     // 6: alpha
        [0.0, 0.6, 0.8, 0.0],     // 7: beta
    ];
    let mut raw = Vec::with_capacity(8 * 4 * 4);
    for row in weights {
        for v in row {
            raw.extend_from_slice(&v.to_le_bytes());
        }
    }

    let mut weight_tensor = Vec::new();
    push_varint_field(&mut weight_tensor, 1, 8);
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
    let type_info = build_tensor_value_info(
        "token_type_ids",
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
    push_bytes_field(&mut graph, 2, b"onnx_test_graph");
    push_bytes_field(&mut graph, 5, &weight_tensor);
    push_bytes_field(&mut graph, 11, &input_ids_info);
    push_bytes_field(&mut graph, 11, &mask_info);
    if with_token_type_ids {
        push_bytes_field(&mut graph, 11, &type_info);
    }
    push_bytes_field(&mut graph, 12, &output_info);

    let mut opset = Vec::new();
    push_bytes_field(&mut opset, 1, b"");
    push_varint_field(&mut opset, 2, 13);

    let mut model = Vec::new();
    push_varint_field(&mut model, 1, 7);
    push_bytes_field(&mut model, 7, &graph);
    push_bytes_field(&mut model, 8, &opset);
    model
}

fn test_tokenizer_json() -> &'static [u8] {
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
    "vocab": {
      "[PAD]": 0,
      "[CLS]": 1,
      "[SEP]": 2,
      "[UNK]": 3,
      "queryprefix": 4,
      "passageprefix": 5,
      "alpha": 6,
      "beta": 7
    }
  }
}"###
}

#[test]
fn embedded_manifest_defines_both_fast_and_precise_tiers() {
    let manifest = ModelManifest::load_embedded().unwrap();
    let fast = manifest.model_for_tier(ModelTier::Fast).unwrap();
    assert_eq!(fast.dim, 512);
    assert_eq!(fast.pooling, PoolingKind::Cls);
    assert_eq!(fast.max_tokens, ONNX_DEFAULT_MAX_TOKENS);
    assert!(!fast.query_prefix.is_empty());

    let precise = manifest.model_for_tier(ModelTier::Precise).unwrap();
    assert_eq!(precise.name, "multilingual-e5-base");
    assert_eq!(precise.dim, 768);
    assert_eq!(precise.pooling, PoolingKind::Mean);
    assert_eq!(precise.query_prefix, "query: ");
    assert_eq!(precise.doc_prefix, "passage: ");
}

#[test]
fn onnx_embedder_supports_cls_and_mean_pooling_prefixes_truncation_and_batching() {
    let tok_bytes = test_tokenizer_json();

    // Model without token_type_ids (like XLM-RoBERTa / multilingual-e5-base) + Mean pooling
    let mean_model = build_gather_onnx_4d(false);
    let mean_emb = OnnxEmbedder::load_from_memory(
        &mean_model,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:mean-test@1#s1".into(),
            tier: Some(ModelTier::Precise),
            display_name: "Mean Test".into(),
            dim: 4,
            max_tokens: 6,
            pooling: PoolingKind::Mean,
            query_prefix: "queryprefix ".into(),
            doc_prefix: "passageprefix ".into(),
            schema_version: 1,
        },
    )
    .unwrap();

    // Verify query vs passage prefix alters resulting embedding deterministically.
    let q_vec = mean_emb.embed(Purpose::Query, &["alpha".into()]).unwrap();
    let d_vec = mean_emb
        .embed(Purpose::Document, &["alpha".into()])
        .unwrap();
    assert_ne!(q_vec[0], d_vec[0]);

    // Compare against exact reference mean over [CLS](1), queryprefix(4), alpha(6), [SEP](2)
    let expected_sum = [1.6_f64, 1.8, 1.0, 0.0];
    let norm = expected_sum.iter().map(|v| v * v).sum::<f64>().sqrt();
    let expected: Vec<f32> = expected_sum.iter().map(|v| (v / norm) as f32).collect();
    let cos: f32 = q_vec[0].iter().zip(&expected).map(|(a, b)| a * b).sum();
    assert!(cos >= 0.9999, "Expected cosine >= 0.9999, got {cos}");

    // Model with token_type_ids (like BERT / bge-small-zh-v1.5) + CLS pooling + batch > 32 + long text truncation
    let cls_model = build_gather_onnx_4d(true);
    let cls_emb = OnnxEmbedder::load_from_memory(
        &cls_model,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:cls-test@1#s1".into(),
            tier: Some(ModelTier::Fast),
            display_name: "CLS Test".into(),
            dim: 4,
            max_tokens: 6,
            pooling: PoolingKind::Cls,
            query_prefix: "queryprefix ".into(),
            doc_prefix: String::new(),
            schema_version: 1,
        },
    )
    .unwrap();

    let mut batch_inputs: Vec<String> = (0..40)
        .map(|i| {
            if i == 0 {
                "alpha ".repeat(100) // triggers truncation to max_tokens=6
            } else {
                "beta".to_string()
            }
        })
        .collect();
    let batch_vecs = cls_emb.embed(Purpose::Document, &batch_inputs).unwrap();
    assert_eq!(batch_vecs.len(), 40);
    for v in &batch_vecs {
        assert_eq!(v.len(), 4);
        // CLS token is [1, 0, 0, 0]
        assert!((v[0] - 1.0).abs() < 1e-5);
    }
    batch_inputs.clear();
}
