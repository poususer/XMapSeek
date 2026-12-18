mod fixtures;

use std::time::Instant;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::dto::{SearchMode, SearchRequest, TopicKind};
use xmapseek_lib::library::diff::{apply_file_diff_tx, FileMetaInput};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::search;
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{DesktopLifecycle, WindowAction};

#[test]
#[ignore = "Performance target suite (10k/100k search, cold start, single-file update, hotkey latency)"]
fn perf_targets_v1_baseline() {
    let ws = temp_workspace("xms_perf_targets");

    // 1. Cold start 100 files / 5,000 topics <= 30s
    let cold_dir = ws.join("cold_maps");
    std::fs::create_dir_all(&cold_dir).unwrap();
    for f_idx in 0..100 {
        let named_children: Vec<(String, String)> = (1..50)
            .map(|t_idx| {
                (
                    format!("n-{f_idx}-{t_idx}"),
                    format!("冷启动节点 {f_idx}-{t_idx}"),
                )
            })
            .collect();
        let refs: Vec<FixtureTopic<'_>> = named_children
            .iter()
            .map(|(id, title)| FixtureTopic::simple(id, title))
            .collect();
        write_xmind_file(
            &cold_dir.join(format!("sub_{}/file_{f_idx:03}.xmind", f_idx % 5)),
            &[(
                "s1",
                "Main",
                FixtureTopic::with_children("root", "画布根", "", vec![], refs),
            )],
        );
    }

    let cold_db = ws.join("cold.db");
    let cold_t0 = Instant::now();
    let cold_storage = Storage::open(&cold_db).unwrap();
    let d_id = cold_storage
        .write(|conn| {
            Ok(
                add_directory_checked(conn, cold_dir.to_str().unwrap(), None)?
                    .0
                    .id,
            )
        })
        .unwrap();
    let report = scan_directory(&cold_storage, d_id, &ScannerConfig::default(), None).unwrap();
    let cold_ms = cold_t0.elapsed().as_millis();
    assert_eq!(report.added, 100);
    assert!(
        cold_ms <= 30_000,
        "Cold start 100 files/5000 topics took {cold_ms}ms > 30000ms"
    );

    // 2. 10k topic lexical search P95 <= 300ms (plus optional 100k observation via XMS_PERF_100K=1)
    let topic_target = if std::env::var("XMS_PERF_100K").as_deref() == Ok("1") {
        100_000usize
    } else {
        10_000usize
    };
    let search_storage = Storage::open(&ws.join("search_perf.db")).unwrap();
    let s_dir = search_storage
        .write(|conn| Ok(insert_or_get_directory(conn, "C:/PerfV1", None)?.id))
        .unwrap();
    let per_file = 250usize;
    let file_cnt = topic_target.div_ceil(per_file);
    let limits = ParserLimits::default();

    for f_idx in 0..file_cnt {
        let count = if f_idx + 1 == file_cnt {
            topic_target - f_idx * per_file
        } else {
            per_file
        };
        let mut children = Vec::with_capacity(count.saturating_sub(1));
        for i in 1..count {
            let gid = f_idx * per_file + i;
            children.push(ParsedTopic {
                id: format!("t-{gid}"),
                kind: TopicKind::Attached,
                title: if gid.is_multiple_of(5) {
                    format!("思维导图中文检索 {gid}")
                } else {
                    format!("FastAPI 重庆模块 {gid}")
                },
                notes_plain: "性能基准测试备注".to_string(),
                labels: vec!["perf".to_string()],
                children: vec![],
            });
        }
        let parsed = ParsedFile {
            format: ParsedFormat::Json,
            sheets: vec![ParsedSheet {
                id: "s1".into(),
                title: "Main".into(),
                ordinal: 0,
                root: ParsedTopic {
                    id: format!("r-{f_idx}"),
                    kind: TopicKind::Root,
                    title: format!("Root {f_idx}"),
                    notes_plain: String::new(),
                    labels: vec![],
                    children,
                },
            }],
        };
        let stem = format!("p_{f_idx:04}");
        let flat = flatten_parsed_file(&stem, &parsed, &limits).unwrap();
        let meta = FileMetaInput {
            dir_id: s_dir,
            rel_path: format!("{stem}.xmind"),
            rel_key: format!("{stem}.xmind"),
            subdir: String::new(),
            file_name: format!("{stem}.xmind"),
            file_stem: stem,
            file_size: 2048,
            mtime_ms: 1,
            file_hash: Some(format!("h-{f_idx}")),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        };
        search_storage
            .write(|conn| apply_file_diff_tx(conn, &meta, &flat))
            .unwrap();
    }

    let cancel = SearchCancellation::new();
    let mut latencies = Vec::new();
    for q in ["中文", "swdt", "FastAPI", "chongqing", "思维导图"] {
        for _ in 0..5 {
            let t0 = Instant::now();
            let resp = search(
                &search_storage,
                &SearchRequest {
                    query: q.into(),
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
            assert!(resp.total > 0);
            latencies.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    latencies.sort_by(f64::total_cmp);
    let p95 =
        latencies[((latencies.len() as f64 * 0.95).ceil() as usize - 1).min(latencies.len() - 1)];

    // 3. Hotkey / Esc transition latency <= 200ms
    let hk_t0 = Instant::now();
    let mut lc = DesktopLifecycle::default();
    assert_eq!(lc.on_escape_pressed(), WindowAction::Hide);
    assert_eq!(lc.on_hotkey_triggered(), WindowAction::ShowAndFocus);
    let hk_us = hk_t0.elapsed().as_micros();

    println!(
        "perf_targets_v1: cold_5k_ms={cold_ms}, topics={topic_target}, search_p95_ms={p95:.2}, hotkey_esc_us={hk_us}"
    );
    if topic_target <= 10_000 {
        assert!(p95 <= 300.0, "10k lexical P95 {p95:.2}ms exceeded 300ms");
    }
    assert!(hk_us <= 200_000);

    let _ = std::fs::remove_dir_all(&ws);
}
