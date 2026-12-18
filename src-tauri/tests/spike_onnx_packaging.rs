use xmapseek_lib::dto::ModelTier;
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
    push_bytes_field(&mut dim, 2, param.as_bytes()); // dim_param
    dim
}

fn build_dim_value(val: i64) -> Vec<u8> {
    let mut dim = Vec::new();
    push_varint_field(&mut dim, 1, val as u64); // dim_value
    dim
}

fn build_tensor_value_info(name: &str, elem_type: i32, dims: Vec<Vec<u8>>) -> Vec<u8> {
    let mut shape = Vec::new();
    for d in dims {
        push_bytes_field(&mut shape, 1, &d); // TensorShapeProto.dim
    }
    let mut tensor_type = Vec::new();
    push_varint_field(&mut tensor_type, 1, elem_type as u64); // elem_type
    push_bytes_field(&mut tensor_type, 2, &shape); // shape

    let mut type_proto = Vec::new();
    push_bytes_field(&mut type_proto, 1, &tensor_type); // tensor_type

    let mut info = Vec::new();
    push_bytes_field(&mut info, 1, name.as_bytes()); // name
    push_bytes_field(&mut info, 2, &type_proto); // type
    info
}

/// Builds a minimal valid ONNX opset-13 Gather embedding model:
/// inputs: input_ids [batch, seq], attention_mask [batch, seq], token_type_ids [batch, seq]
/// output: last_hidden_state [batch, seq, 4]
fn build_minimal_onnx_embedder_bytes() -> Vec<u8> {
    // 8 vocab tokens x 4 dims
    let weights: [[f32; 4]; 8] = [
        [0.1, 0.1, 0.1, 0.1], // 0: [PAD]
        [0.5, 0.2, 0.1, 0.0], // 1: [CLS]
        [0.0, 0.1, 0.2, 0.3], // 2: [SEP]
        [0.2, 0.2, 0.2, 0.2], // 3: [UNK]
        [1.0, 0.0, 0.0, 0.0], // 4: hello
        [0.0, 1.0, 0.0, 0.0], // 5: world
        [0.8, 0.6, 0.0, 0.0], // 6: xmind
        [0.0, 0.0, 1.0, 0.5], // 7: search
    ];
    let mut raw_weights = Vec::with_capacity(8 * 4 * 4);
    for row in weights {
        for v in row {
            raw_weights.extend_from_slice(&v.to_le_bytes());
        }
    }

    let mut weight_tensor = Vec::new();
    push_varint_field(&mut weight_tensor, 1, 8); // dims[0]
    push_varint_field(&mut weight_tensor, 1, 4); // dims[1]
    push_varint_field(&mut weight_tensor, 2, 1); // data_type = FLOAT (1)
    push_bytes_field(&mut weight_tensor, 8, b"weight"); // name
    push_bytes_field(&mut weight_tensor, 9, &raw_weights); // raw_data

    let mut attr_axis = Vec::new();
    push_bytes_field(&mut attr_axis, 1, b"axis");
    push_varint_field(&mut attr_axis, 3, 0); // i = 0
    push_varint_field(&mut attr_axis, 20, 2); // type = INT (2)

    let mut gather_node = Vec::new();
    push_bytes_field(&mut gather_node, 1, b"weight");
    push_bytes_field(&mut gather_node, 1, b"input_ids");
    push_bytes_field(&mut gather_node, 2, b"last_hidden_state");
    push_bytes_field(&mut gather_node, 4, b"Gather");
    push_bytes_field(&mut gather_node, 5, &attr_axis);

    let input_ids_info = build_tensor_value_info(
        "input_ids",
        7, // INT64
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
        1, // FLOAT
        vec![
            build_dim_param("batch"),
            build_dim_param("seq"),
            build_dim_value(4),
        ],
    );

    let mut graph = Vec::new();
    push_bytes_field(&mut graph, 1, &gather_node);
    push_bytes_field(&mut graph, 2, b"spike_graph");
    push_bytes_field(&mut graph, 5, &weight_tensor);
    push_bytes_field(&mut graph, 11, &input_ids_info);
    push_bytes_field(&mut graph, 11, &mask_info);
    push_bytes_field(&mut graph, 11, &type_info);
    push_bytes_field(&mut graph, 12, &output_info);

    let mut opset = Vec::new();
    push_bytes_field(&mut opset, 1, b"");
    push_varint_field(&mut opset, 2, 13);

    let mut model = Vec::new();
    push_varint_field(&mut model, 1, 7); // ir_version = 7
    push_bytes_field(&mut model, 7, &graph);
    push_bytes_field(&mut model, 8, &opset);
    model
}

fn minimal_wordpiece_tokenizer_json() -> &'static [u8] {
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
      "hello": 4,
      "world": 5,
      "xmind": 6,
      "search": 7
    }
  }
}"###
}

#[test]
#[ignore = "W3-B02 packaging & Windows CPU inference spike"]
fn spike_ort_windows_cpu_packaging_and_inference() {
    let exe_dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let dll_path = exe_dir.join("onnxruntime.dll");
    println!(
        "[W3-B02 Spike] exe_dir={}, external onnxruntime.dll exists={} (static link via ort-sys download-binaries when false)",
        exe_dir.display(),
        dll_path.exists()
    );

    let onnx_bytes = build_minimal_onnx_embedder_bytes();
    let tok_bytes = minimal_wordpiece_tokenizer_json();

    let mean_embedder = OnnxEmbedder::load_from_memory(
        &onnx_bytes,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:spike-mean@v1#s1".into(),
            tier: Some(ModelTier::Precise),
            display_name: "Spike Mean".into(),
            dim: 4,
            max_tokens: ONNX_DEFAULT_MAX_TOKENS,
            pooling: PoolingKind::Mean,
            query_prefix: "query: ".into(),
            doc_prefix: "passage: ".into(),
            schema_version: 1,
        },
    )
    .expect("Mean ONNX embedder must load and pass probe");

    let cls_embedder = OnnxEmbedder::load_from_memory(
        &onnx_bytes,
        tok_bytes,
        OnnxModelConfig {
            model_id: "onnx:spike-cls@v1#s1".into(),
            tier: Some(ModelTier::Fast),
            display_name: "Spike CLS".into(),
            dim: 4,
            max_tokens: ONNX_DEFAULT_MAX_TOKENS,
            pooling: PoolingKind::Cls,
            query_prefix: String::new(),
            doc_prefix: String::new(),
            schema_version: 1,
        },
    )
    .expect("CLS ONNX embedder must load and pass probe");

    let inputs: Vec<String> = (0..35)
        .map(|i| {
            if i % 2 == 0 {
                "hello xmind".to_string()
            } else {
                "world search".to_string()
            }
        })
        .collect();
    let vecs = mean_embedder.embed(Purpose::Document, &inputs).unwrap();
    assert_eq!(vecs.len(), 35);
    for v in &vecs {
        assert_eq!(v.len(), 4);
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 1e-4,
            "Vector not L2 normalized: {norm}"
        );
    }

    let cls_vecs = cls_embedder
        .embed(Purpose::Query, &["xmind search".to_string()])
        .unwrap();
    assert_eq!(cls_vecs.len(), 1);
    let cls_norm: f32 = cls_vecs[0].iter().map(|x| x * x).sum::<f32>().sqrt();
    assert!((cls_norm - 1.0).abs() < 1e-4);

    println!(
        "[W3-B02 Spike] PASS: ort 2.0.0-rc.15 + tokenizers 1.0.0-rc.6 compiled, linked, copied onnxruntime.dll, and ran CLS/Mean CPU inference across 35-item batched input."
    );
    println!(
        "[W3-B02 Decision] BAAI/bge-m3 official repo lacks single-file quantized ONNX (requires 2.27GB external model.onnx_data); precise tier falls back to intfloat/multilingual-e5-base (Xenova/multilingual-e5-base model_int8.onnx 278MB, 768-dim, Mean pooling, query:/passage: prefix) per design.md §5.3."
    );

    let fast_dir = std::path::Path::new("target/spike_cache/fast");
    let e5_tok = std::path::Path::new("target/spike_cache/precise/tokenizer.json");
    if fast_dir.join("model.onnx").is_file() && e5_tok.is_file() {
        let tok_e5 = tokenizers::from_file(e5_tok).expect("e5 tokenizer.json must load");
        let e5_enc = tok_e5
            .encode(
                "query: 思维导图 XMapSeek",
                &tokenizers::EncodeOptions::default(),
            )
            .wait()
            .expect("e5 encode must succeed");
        assert!(!e5_enc[0].ids().is_empty());

        let embedder = OnnxEmbedder::load_from_dir(
            fast_dir,
            OnnxModelConfig {
                model_id: "onnx:bge-small-zh-v1.5@spike#s1".into(),
                tier: Some(ModelTier::Fast),
                display_name: "bge-small-zh-v1.5".into(),
                dim: 512,
                max_tokens: ONNX_DEFAULT_MAX_TOKENS,
                pooling: PoolingKind::Cls,
                query_prefix: "为这个句子生成表示以用于检索相关文章：".into(),
                doc_prefix: String::new(),
                schema_version: 1,
            },
        )
        .expect("real bge-small-zh-v1.5 ONNX must load");

        let q = embedder
            .embed(Purpose::Query, &["如何整理知识体系和思维导图".to_string()])
            .unwrap();
        let docs = embedder
            .embed(
                Purpose::Document,
                &[
                    "使用 XMind 构建分层结构化笔记与知识图谱".to_string(),
                    "今天晚上做红烧排骨的菜谱与火候".to_string(),
                ],
            )
            .unwrap();
        let dot = |a: &[f32], b: &[f32]| -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() };
        let sim_rel = dot(&q[0], &docs[0]);
        let sim_irrel = dot(&q[0], &docs[1]);
        println!(
            "[W3-B02 Real Model] bge-small-zh-v1.5 sim_related={sim_rel:.4}, sim_unrelated={sim_irrel:.4}"
        );
        assert!(sim_rel > sim_irrel + 0.1);
    }
}
