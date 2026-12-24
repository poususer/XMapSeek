mod fixtures;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::dto::{ExclusionKind, PathFilter, SearchMode, SearchRequest, TopicKind};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::watcher::{LibraryWatcher, NoopEventSink, WatcherConfig};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::{ScopedQuery, SearchCancellation};
use xmapseek_lib::search::service::{search, search_on_conn};
use xmapseek_lib::semantic::vector::{
    search_vectors_top_k, search_vectors_top_k_chunked, write_embeddings_batch_if_fresh,
    VectorWriteItem,
};
use xmapseek_lib::semantic::worker::{
    NoopSemanticSink, QueryActivityGate, SemanticWorker, WorkerConfig,
};
use xmapseek_lib::storage::directories::{insert_or_get_directory, set_directory_enabled};
use xmapseek_lib::storage::exclusions::add_exclusion_and_materialize;
use xmapseek_lib::storage::model_registry::{upsert_model, UpsertModelInput};
use xmapseek_lib::storage::Storage;
use xmapseek_lib::{DesktopLifecycle, WindowAction};

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0
    }
    fn usize(&mut self, bound: usize) -> usize {
        (self.next() >> 32) as usize % bound
    }
}

#[test]
fn invariant_desktop_lifecycle_never_reaches_illegal_state() {
    let mut rng = Lcg(0xDEAD_BEEF_CAFE_BABEu64);
    for trial in 0..50 {
        let mut lc = DesktopLifecycle::new(trial % 2 == 0, true);
        assert!(lc.invariants_hold());
        for _step in 0..100 {
            let was_quitting = lc.quitting;
            let action = match rng.usize(10) {
                0 => lc.on_hotkey_triggered(),
                1 => lc.on_tray_toggle(),
                2 => lc.on_show_requested(),
                3 => lc.on_hide_requested(),
                4 => lc.on_escape_pressed(),
                5 => lc.on_second_instance(),
                6 => lc.on_close_requested(),
                7 => {
                    lc.set_focused(true);
                    WindowAction::Noop
                }
                8 => {
                    lc.set_focused(false);
                    WindowAction::Noop
                }
                _ => {
                    if rng.usize(12) == 0 {
                        lc.begin_quit();
                    }
                    WindowAction::Noop
                }
            };
            assert!(lc.invariants_hold(), "Lifecycle invariant violated: {lc:?}");
            if was_quitting {
                assert!(lc.quitting, "quitting must be terminal");
                assert!(
                    matches!(action, WindowAction::Noop | WindowAction::AllowClose),
                    "post-quit action must be Noop or AllowClose, got {action:?}"
                );
            }
        }
    }
}

#[test]
fn invariant_idle_background_threads_zero_wakeups() {
    let ws = temp_workspace("xms_zero_idle_wakeups");
    let maps = ws.join("maps");
    write_xmind_file(
        &maps.join("a.xmind"),
        &[("s1", "Main", FixtureTopic::simple("root", "IdleTest"))],
    );
    let storage = Storage::open(&ws.join("idle.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, maps.to_str().unwrap(), None)?.0))
        .unwrap();

    let watcher = LibraryWatcher::start(
        storage.clone(),
        WatcherConfig::default(),
        Arc::new(NoopEventSink),
    )
    .unwrap();
    watcher.watch_and_scan_directory(dir.id).unwrap();

    let worker = SemanticWorker::start(
        storage.clone(),
        WorkerConfig {
            idle_poll_interval: Duration::from_millis(20),
            ..Default::default()
        },
        QueryActivityGate::new(),
        Arc::new(NoopSemanticSink),
    );

    // Let threads settle into their parked state.
    std::thread::sleep(Duration::from_millis(80));
    let w_before = watcher.worker_wakeups_for_test();
    let s_before = worker.worker_wakeups_for_test();

    // Sleep 400ms completely idle: previously watcher woke ~8 times and worker woke ~20 times.
    std::thread::sleep(Duration::from_millis(400));
    let w_after = watcher.worker_wakeups_for_test();
    let s_after = worker.worker_wakeups_for_test();

    assert_eq!(
        w_after - w_before,
        0,
        "Idle LibraryWatcher must perform 0 wakeups (was {})",
        w_after - w_before
    );
    assert_eq!(
        s_after - s_before,
        0,
        "Idle SemanticWorker (Off) must perform 0 wakeups (was {})",
        s_after - s_before
    );

    worker.shutdown();
    watcher.shutdown();
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn invariant_lexical_index_matches_sqlite_ground_truth_across_mutations() {
    let ws = temp_workspace("xms_lex_equiv");
    let storage = Storage::open(&ws.join("equiv.db")).unwrap();
    let (d1, d2) = storage
        .write(|conn| {
            let a = insert_or_get_directory(conn, "C:/Eq1", None)?.id;
            let b = insert_or_get_directory(conn, "C:/Eq2", None)?.id;
            Ok((a, b))
        })
        .unwrap();

    let limits = ParserLimits::default();
    let specs = [
        (
            d1,
            "arch/sys.xmind",
            "arch",
            "sys",
            vec![
                ("t1", "中文", "notes 100% _literal_", vec!["tagA"]),
                (
                    "t2",
                    "思维导图中文检索",
                    "FastAPI 路由与缓存",
                    vec!["架构", "中文"],
                ),
                ("t3", "重庆银行执行计划", "调优与规划", vec!["规划"]),
                ("t4", "abxba", "out of order bigram check", vec![]),
            ],
        ),
        (
            d1,
            "root.xmind",
            "",
            "root",
            vec![
                ("r1", "旅游攻略", "中文备忘录", vec!["travel"]),
                ("r2", "FastAPI 服务", "API 设计", vec!["backend"]),
            ],
        ),
        (
            d2,
            "secret/priv.xmind",
            "secret",
            "priv",
            vec![("p1", "中文私密节点", "包含中文与 FastAPI", vec!["secret"])],
        ),
    ];

    let mut file_ids = Vec::new();
    for (dir_id, rel, sub, stem, items) in specs {
        let children: Vec<ParsedTopic> = items
            .into_iter()
            .map(|(id, title, notes, labels)| ParsedTopic {
                id: id.into(),
                kind: TopicKind::Attached,
                title: title.into(),
                notes_plain: notes.into(),
                labels: labels.into_iter().map(str::to_string).collect(),
                children: vec![],
            })
            .collect();
        let parsed = ParsedFile {
            format: ParsedFormat::Json,
            sheets: vec![ParsedSheet {
                id: "s1".into(),
                title: "Main".into(),
                ordinal: 0,
                root: ParsedTopic {
                    id: format!("root-{stem}"),
                    kind: TopicKind::Root,
                    title: format!("画布 {stem}"),
                    notes_plain: String::new(),
                    labels: vec![],
                    children,
                },
            }],
        };
        let flat = flatten_parsed_file(stem, &parsed, &limits).unwrap();
        let out = apply_file_diff(
            &storage,
            &FileMetaInput {
                dir_id,
                rel_path: rel.into(),
                rel_key: rel.to_lowercase(),
                subdir: sub.into(),
                file_name: format!("{stem}.xmind"),
                file_stem: stem.into(),
                file_size: 100,
                mtime_ms: 1,
                file_hash: Some(stem.into()),
                format: "json".into(),
                parser_version: 1,
                sheet_count: 1,
            },
            &flat,
        )
        .unwrap();
        file_ids.push(out.file.id);
    }

    let queries = [
        "中",
        "中文",
        "swdt",
        "chongqing",
        "cq",
        "lv",
        "FastAPI",
        "stapi",
        "%",
        "_",
        "aba",
        "规划",
        "不存在的词",
    ];

    let assert_all_match = |storage: &Storage| {
        let scopes: Vec<(Option<Vec<PathFilter>>, Option<i64>)> = vec![
            (None, None),
            (
                Some(vec![PathFilter {
                    dir_id: d1,
                    subdir: None,
                }]),
                None,
            ),
            (
                Some(vec![PathFilter {
                    dir_id: d1,
                    subdir: Some("arch".into()),
                }]),
                None,
            ),
            (
                Some(vec![PathFilter {
                    dir_id: d1,
                    subdir: Some(String::new()),
                }]),
                None,
            ),
            (
                Some(vec![PathFilter {
                    dir_id: d2,
                    subdir: Some("secret".into()),
                }]),
                None,
            ),
            (None, Some(file_ids[0])),
        ];
        for (pf, fid) in scopes {
            for q in queries {
                let req = SearchRequest {
                    query: q.into(),
                    mode: SearchMode::Lexical,
                    limit: Some(50),
                    offset: Some(0),
                    path_filters: pf.clone(),
                    file_id: fid,
                    request_id: None,
                };
                let fast = search(storage, &req, None).unwrap();
                let truth = storage
                    .read(|conn| {
                        search_on_conn(conn, &req, SearchCancellation::noop_token(), false)
                    })
                    .unwrap();
                assert_eq!(fast.total, truth.total, "total mismatch for q={q}");
                assert_eq!(
                    fast.truncated, truth.truncated,
                    "truncated mismatch for q={q}"
                );
                assert_eq!(fast.coverage, truth.coverage, "coverage mismatch for q={q}");
                assert_eq!(fast.degraded, truth.degraded, "degraded mismatch for q={q}");
                assert_eq!(
                    fast.hits.len(),
                    truth.hits.len(),
                    "hits.len mismatch for q={q}"
                );
                for (a, b) in fast.hits.iter().zip(truth.hits.iter()) {
                    assert_eq!(a.topic_id, b.topic_id, "topic_id mismatch for q={q}");
                    assert_eq!(a.matched_by, b.matched_by, "matched_by mismatch for q={q}");
                    assert_eq!(
                        a.title_ranges, b.title_ranges,
                        "title_ranges mismatch for q={q}"
                    );
                    assert_eq!(a.rank, b.rank, "rank mismatch for q={q}");
                }
            }
        }
    };

    // Phase 1: baseline equivalence
    assert_all_match(&storage);

    // Phase 2: exclude subdir "secret" -> cache must invalidate immediately
    storage
        .write(|conn| {
            add_exclusion_and_materialize(conn, d2, ExclusionKind::Dir, "secret")?;
            Ok(())
        })
        .unwrap();
    assert_all_match(&storage);

    // Phase 3: disable d1 -> cache must invalidate immediately
    storage
        .write(|conn| {
            set_directory_enabled(conn, d1, false)?;
            Ok(())
        })
        .unwrap();
    assert_all_match(&storage);

    // Phase 4: re-enable d1 and delete topics_fts -> degraded_fallback must match ground truth!
    storage
        .write(|conn| {
            set_directory_enabled(conn, d1, true)?;
            conn.execute("DELETE FROM topics_fts", [])?;
            Ok(())
        })
        .unwrap();
    assert_all_match(&storage);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn stress_concurrent_search_cancel_and_live_mutations() {
    let ws = temp_workspace("xms_stress_concurrent");
    let storage = Storage::open(&ws.join("stress.db")).unwrap();
    let dir_id = storage
        .write(|conn| Ok(insert_or_get_directory(conn, "C:/Stress", None)?.id))
        .unwrap();
    let limits = ParserLimits::default();

    let make_file = |f_idx: usize, rev: usize| -> (FileMetaInput, Vec<_>) {
        let children: Vec<ParsedTopic> = (0..100)
            .map(|i| ParsedTopic {
                id: format!("t-{f_idx}-{i}"),
                kind: TopicKind::Attached,
                title: format!("并发压测节点 {f_idx}-{i} rev{rev}"),
                notes_plain: format!("FastAPI 备注 {i}"),
                labels: vec!["stress".into()],
                children: vec![],
            })
            .collect();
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
        let stem = format!("s_{f_idx:02}");
        let flat = flatten_parsed_file(&stem, &parsed, &limits).unwrap();
        let meta = FileMetaInput {
            dir_id,
            rel_path: format!("{stem}.xmind"),
            rel_key: format!("{stem}.xmind"),
            subdir: String::new(),
            file_name: format!("{stem}.xmind"),
            file_stem: stem,
            file_size: 1024,
            mtime_ms: rev as i64,
            file_hash: Some(format!("h-{f_idx}-{rev}")),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        };
        (meta, flat)
    };

    for f_idx in 0..10 {
        let (meta, flat) = make_file(f_idx, 0);
        apply_file_diff(&storage, &meta, &flat).unwrap();
    }

    let cancel = Arc::new(SearchCancellation::new());
    let stop = Arc::new(AtomicBool::new(false));

    std::thread::scope(|scope| {
        // 1 live writer thread mutating files concurrently
        let st_w = storage.clone();
        let stop_w = Arc::clone(&stop);
        let writer = scope.spawn(move || {
            for rev in 1..=15 {
                let (meta, flat) = make_file(rev % 10, rev);
                apply_file_diff(&st_w, &meta, &flat).unwrap();
            }
            stop_w.store(true, Ordering::SeqCst);
        });

        // 6 concurrent reader threads firing rapid cancellable queries
        let mut readers = Vec::new();
        for tid in 0..6 {
            let st_r = storage.clone();
            let c_r = Arc::clone(&cancel);
            let stop_r = Arc::clone(&stop);
            readers.push(scope.spawn(move || {
                let mut ok_count = 0usize;
                let mut cancelled_count = 0usize;
                for i in 0..80 {
                    let req = SearchRequest {
                        query: if i % 2 == 0 {
                            "压测节点".into()
                        } else {
                            "FastAPI".into()
                        },
                        mode: SearchMode::Lexical,
                        limit: Some(20),
                        offset: Some(0),
                        path_filters: None,
                        file_id: None,
                        request_id: Some(format!("t{tid}-{i}")),
                    };
                    match search(&st_r, &req, Some(&c_r)) {
                        Ok(resp) => {
                            assert!(resp.total > 0);
                            ok_count += 1;
                        }
                        Err(err) if err.code == ErrorCode::Cancelled => {
                            cancelled_count += 1;
                        }
                        Err(err) => panic!("Unexpected search error under stress: {err:?}"),
                    }
                    if stop_r.load(Ordering::SeqCst) && i >= 20 {
                        break;
                    }
                }
                (ok_count, cancelled_count)
            }));
        }

        writer.join().unwrap();
        let mut total_ok = 0usize;
        for r in readers {
            let (ok, _c) = r.join().unwrap();
            total_ok += ok;
        }
        assert!(total_ok > 0);
    });

    // Final non-cancellable query must see the latest committed revision!
    let final_resp = search(
        &storage,
        &SearchRequest {
            query: "rev15".into(),
            mode: SearchMode::Lexical,
            limit: Some(50),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: None,
        },
        None,
    )
    .unwrap();
    assert_eq!(final_resp.total, 100);

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn invariant_zero_copy_vector_scan_matches_chunked_scan_exactly() {
    let ws = temp_workspace("xms_vec_equiv");
    let storage = Storage::open(&ws.join("vec.db")).unwrap();
    let model_id = "onnx:equiv@1#s1";
    let dir_id = storage
        .write(|conn| {
            upsert_model(
                conn,
                &UpsertModelInput {
                    model_id: model_id.into(),
                    kind: "onnx".into(),
                    tier: Some("fast".into()),
                    display_name: "Eq".into(),
                    dim: 128,
                    schema_version: 1,
                    config_json: "{}".into(),
                    is_active: true,
                },
            )?;
            Ok(insert_or_get_directory(conn, "C:/VecEq", None)?.id)
        })
        .unwrap();

    let children: Vec<ParsedTopic> = (0..1000)
        .map(|i| ParsedTopic {
            id: format!("v-{i}"),
            kind: TopicKind::Attached,
            title: format!("Vector Node {i}"),
            notes_plain: String::new(),
            labels: vec![],
            children: vec![],
        })
        .collect();
    let parsed = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "v-root".into(),
                kind: TopicKind::Root,
                title: "Root".into(),
                notes_plain: String::new(),
                labels: vec![],
                children,
            },
        }],
    };
    let flat = flatten_parsed_file("v", &parsed, &ParserLimits::default()).unwrap();
    apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id,
            rel_path: "v.xmind".into(),
            rel_key: "v.xmind".into(),
            subdir: String::new(),
            file_name: "v.xmind".into(),
            file_stem: "v".into(),
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("hv".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat,
    )
    .unwrap();

    let rows: Vec<(i64, String)> = storage
        .read(|conn| {
            let mut stmt = conn.prepare("SELECT id, embed_hash FROM topics ORDER BY id ASC")?;
            let r = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(r.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();

    let mut rng = Lcg(0x1234_5678_9ABC_DEF0u64);
    let items: Vec<VectorWriteItem> = rows
        .into_iter()
        .map(|(pk, hash)| {
            let vec: Vec<f32> = (0..128)
                .map(|_| ((rng.next() >> 40) as f32) / 16_777_216.0 - 0.5)
                .collect();
            VectorWriteItem {
                topic_pk: pk,
                embed_hash: hash,
                vec,
            }
        })
        .collect();
    write_embeddings_batch_if_fresh(&storage, model_id, &items).unwrap();

    let query: Vec<f32> = (0..128)
        .map(|i| if i % 3 == 0 { 0.8 } else { -0.2 })
        .collect();

    let (fast, chunked) = storage
        .read(|conn| {
            let a = search_vectors_top_k(conn, model_id, &query, &ScopedQuery::new(""), 50)?;
            let b = search_vectors_top_k_chunked(
                conn,
                model_id,
                &query,
                &ScopedQuery::new(""),
                50,
                37,
            )?;
            Ok((a, b))
        })
        .unwrap();

    assert_eq!(fast.len(), 50);
    assert_eq!(fast.len(), chunked.len());
    for (a, b) in fast.iter().zip(chunked.iter()) {
        assert_eq!(a.topic_pk, b.topic_pk);
        assert!((a.score - b.score).abs() < 1e-12);
    }

    let _ = std::fs::remove_dir_all(&ws);
}
