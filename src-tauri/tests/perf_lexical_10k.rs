mod fixtures;

use std::time::Instant;

use fixtures::temp_workspace;
use xmapseek_lib::dto::{SearchMode, SearchRequest, TopicKind};
use xmapseek_lib::library::diff::{apply_file_diff_tx, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::search;
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::Storage;

#[test]
#[ignore = "10k topic lexical search latency baseline (set XMS_PERF_TOPICS=10000)"]
fn perf_lexical_10k_p95_under_300ms() {
    let total_topics: usize = std::env::var("XMS_PERF_TOPICS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000);

    let ws = temp_workspace("xms_perf_10k");
    let storage = Storage::open(&ws.join("perf.db")).unwrap();
    let dir_id = storage
        .write(|conn| Ok(insert_or_get_directory(conn, "C:/Perf", None)?.id))
        .unwrap();

    let topics_per_file = 200usize;
    let file_count = total_topics.div_ceil(topics_per_file);
    let limits = ParserLimits::default();

    let seed_start = Instant::now();
    for f_idx in 0..file_count {
        let count_in_file = if f_idx + 1 == file_count {
            total_topics - f_idx * topics_per_file
        } else {
            topics_per_file
        };
        let mut children = Vec::with_capacity(count_in_file.saturating_sub(1));
        for t_idx in 1..count_in_file {
            let global_id = f_idx * topics_per_file + t_idx;
            let (title, notes, labels) = match global_id % 10 {
                0 => (
                    format!("思维导图架构节点 {global_id}"),
                    "包含 FastAPI 路由与缓存设计说明".to_string(),
                    vec!["架构".to_string(), "v1".to_string()],
                ),
                1 => (
                    format!("中文检索索引优化 {global_id}"),
                    "支持单字双字和拼音检索 100% _ready_".to_string(),
                    vec!["search".to_string()],
                ),
                2 => (
                    format!("重庆分部研发规划 {global_id}"),
                    "季度目标拆解与交付里程碑".to_string(),
                    vec!["规划".to_string()],
                ),
                _ => (
                    format!("常规业务模块主题 {global_id}"),
                    format!("详细技术方案与依赖记录编号 #{global_id}"),
                    vec!["module".to_string()],
                ),
            };
            children.push(ParsedTopic {
                id: format!("t-{global_id}"),
                kind: TopicKind::Attached,
                title,
                notes_plain: notes,
                labels,
                children: vec![],
            });
        }

        let parsed = ParsedFile {
            format: ParsedFormat::Json,
            sheets: vec![ParsedSheet {
                id: format!("s-{f_idx}"),
                title: "Main".to_string(),
                ordinal: 0,
                root: ParsedTopic {
                    id: format!("r-{f_idx}"),
                    kind: TopicKind::Root,
                    title: format!("导图画布 {f_idx}"),
                    notes_plain: String::new(),
                    labels: vec![],
                    children,
                },
            }],
        };
        let stem = format!("perf_{f_idx:03}");
        let flat = flatten_parsed_file(&stem, &parsed, &limits).unwrap();
        let meta = FileMetaInput {
            dir_id,
            rel_path: format!("sub/{stem}.xmind"),
            rel_key: format!("sub/{stem}.xmind"),
            subdir: "sub".to_string(),
            file_name: format!("{stem}.xmind"),
            file_stem: stem,
            file_size: 4096,
            mtime_ms: 1000,
            file_hash: Some(format!("h-{f_idx}")),
            format: "json".to_string(),
            parser_version: 1,
            sheet_count: 1,
        };
        storage
            .write(|conn| apply_file_diff_tx(conn, &meta, &flat))
            .unwrap();
    }
    let seed_ms = seed_start.elapsed().as_millis();

    let (fts_bytes, lex_bytes): (i64, i64) = storage
        .read(|conn| {
            let fts_len: i64 =
                conn.query_row("SELECT COALESCE(SUM(LENGTH(terms)), 0) FROM topics_fts", [], |r| {
                    r.get(0)
                })?;
            let lex_len: i64 = conn.query_row(
                "SELECT COALESCE(SUM(LENGTH(title_fold) + LENGTH(notes_fold) + LENGTH(labels_fold) + LENGTH(pinyin_full) + LENGTH(pinyin_init)), 0) FROM topic_lex",
                [],
                |r| r.get(0),
            )?;
            Ok((fts_len, lex_len))
        })
        .unwrap();

    let queries = [
        "中",
        "文检",
        "staP",
        "zhongwen",
        "zw",
        "chongqing",
        "swdt",
        "%",
        "常规业务",
        "思维导图",
    ];
    let cancel = SearchCancellation::new();

    // Warmup
    for q in queries {
        let _ = search(
            &storage,
            &SearchRequest {
                query: q.to_string(),
                mode: SearchMode::Lexical,
                limit: Some(50),
                offset: Some(0),
                path_filters: None,
                file_id: None,
                request_id: None,
            },
            Some(&cancel),
        )
        .unwrap();
    }

    let mut latencies_ms = Vec::with_capacity(60);
    for round in 0..6 {
        for q in queries {
            let t0 = Instant::now();
            let resp = search(
                &storage,
                &SearchRequest {
                    query: q.to_string(),
                    mode: SearchMode::Lexical,
                    limit: Some(50),
                    offset: Some(0),
                    path_filters: None,
                    file_id: None,
                    request_id: Some(format!("p-{round}-{q}")),
                },
                Some(&cancel),
            )
            .unwrap();
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert!(resp.total > 0, "expected hits for query '{q}'");
            latencies_ms.push(elapsed_ms);
        }
    }

    latencies_ms.sort_by(f64::total_cmp);
    let p50 = latencies_ms[latencies_ms.len() / 2];
    let p95_idx = ((latencies_ms.len() as f64) * 0.95).ceil() as usize - 1;
    let p95 = latencies_ms[p95_idx.min(latencies_ms.len() - 1)];
    let max_ms = *latencies_ms.last().unwrap();

    println!(
        "perf_lexical_10k: topics={total_topics}, seed_ms={seed_ms}, fts_bytes={fts_bytes}, lex_bytes={lex_bytes}, p50_ms={p50:.2}, p95_ms={p95:.2}, max_ms={max_ms:.2}"
    );
    assert!(p95 <= 300.0, "P95 latency {p95:.2}ms exceeded 300ms target");

    let _ = std::fs::remove_dir_all(&ws);
}
