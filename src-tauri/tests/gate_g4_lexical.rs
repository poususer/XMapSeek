mod fixtures;

use fixtures::{temp_workspace, write_xmind_file, FixtureTopic};
use xmapseek_lib::commands::search::search_impl;
use xmapseek_lib::dto::{MatchBy, SearchMode, SearchRequest};
use xmapseek_lib::library::exclusion::add_directory_checked;
use xmapseek_lib::library::scanner::{scan_directory, ScannerConfig};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::storage::Storage;

#[test]
fn gate_g4_lexical_cjk_english_pinyin_symbols_and_negatives() {
    let ws = temp_workspace("xms_g4");
    let root = ws.join("maps");
    std::fs::create_dir_all(&root).unwrap();

    write_xmind_file(
        &root.join("g4.xmind"),
        &[(
            "s1",
            "G4",
            FixtureTopic::with_children(
                "root",
                "测试集",
                "",
                vec![],
                vec![
                    FixtureTopic::with_children(
                        "n_zwjs",
                        "中文检索",
                        "包含 100% 与 _snake_case_ 符号",
                        vec!["核心"],
                        vec![],
                    ),
                    FixtureTopic::with_children(
                        "n_fastapi",
                        "FastAPI",
                        "高性能接口",
                        vec!["api"],
                        vec![],
                    ),
                    FixtureTopic::with_children("n_cq", "重庆", "", vec![], vec![]),
                    FixtureTopic::with_children("n_swdt", "思维导图", "", vec![], vec![]),
                    // Negative cases:
                    // 1) out-of-order bigram: "abxba" has ab & ba, must NOT match "aba"
                    FixtureTopic::with_children("n_bad_bigram", "abxba", "", vec![], vec![]),
                    // 2) cross-field concatenation: title "中" + notes "文", must NOT match "中文"
                    FixtureTopic::with_children("n_cross_field", "中", "文", vec![], vec![]),
                    // 3) cross-label concatenation: labels ["pq", "rs"], must NOT match "qr"
                    FixtureTopic::with_children(
                        "n_cross_label",
                        "标签边界",
                        "",
                        vec!["pq", "rs"],
                        vec![],
                    ),
                ],
            ),
        )],
    );

    let storage = Storage::open(&ws.join("g4.db")).unwrap();
    let dir = storage
        .write(|conn| Ok(add_directory_checked(conn, root.to_str().unwrap(), None)?.0))
        .unwrap();
    scan_directory(&storage, dir.id, &ScannerConfig::default(), None).unwrap();

    let cancel = SearchCancellation::new();
    let run_q = |q: &str| {
        search_impl(
            &storage,
            &cancel,
            SearchRequest {
                query: q.to_string(),
                mode: SearchMode::Lexical,
                limit: Some(50),
                offset: Some(0),
                path_filters: None,
                file_id: None,
                request_id: None,
            },
        )
        .unwrap()
    };

    // "中" hits n_zwjs and n_cross_field
    let r_zhong = run_q("中");
    let zhong_ids: Vec<&str> = r_zhong.hits.iter().map(|h| h.topic_id.as_str()).collect();
    assert!(zhong_ids.contains(&"n_zwjs"));
    assert!(zhong_ids.contains(&"n_cross_field"));

    // "文检" hits ONLY n_zwjs
    let r_wj = run_q("文检");
    assert_eq!(r_wj.total, 1);
    assert_eq!(r_wj.hits[0].topic_id, "n_zwjs");
    assert_eq!(r_wj.hits[0].title_ranges, vec![[1, 3]]);

    // "staP" (mixed case) -> hits "FastAPI" at UTF-16 range [2, 6]
    let r_stap = run_q("staP");
    assert_eq!(r_stap.total, 1);
    assert_eq!(r_stap.hits[0].topic_id, "n_fastapi");
    assert_eq!(r_stap.hits[0].title_ranges, vec![[2, 6]]);
    assert!(r_stap.hits[0].matched_by.contains(&MatchBy::Substring));

    // "zhongwen" -> hits "中文检索" via FullPinyin
    let r_zw_full = run_q("zhongwen");
    assert_eq!(r_zw_full.total, 1);
    assert_eq!(r_zw_full.hits[0].topic_id, "n_zwjs");
    assert!(r_zw_full.hits[0].matched_by.contains(&MatchBy::FullPinyin));

    // "zw" -> hits "中文检索" via Initials
    let r_zw_init = run_q("zw");
    assert_eq!(r_zw_init.total, 1);
    assert_eq!(r_zw_init.hits[0].topic_id, "n_zwjs");
    assert!(r_zw_init.hits[0].matched_by.contains(&MatchBy::Initials));

    // "chongqing" -> hits "重庆" (polyphone phrase-first!)
    let r_cq = run_q("chongqing");
    assert_eq!(r_cq.total, 1);
    assert_eq!(r_cq.hits[0].topic_id, "n_cq");
    assert!(r_cq.hits[0].matched_by.contains(&MatchBy::FullPinyin));

    // "swdt" -> hits "思维导图"
    let r_swdt = run_q("swdt");
    assert_eq!(r_swdt.total, 1);
    assert_eq!(r_swdt.hits[0].topic_id, "n_swdt");
    assert!(r_swdt.hits[0].matched_by.contains(&MatchBy::Initials));

    // Literal '%' and '_' -> hit ONLY n_zwjs notes, NOT wildcards matching all 8 nodes
    let r_pct = run_q("%");
    assert_eq!(r_pct.total, 1);
    assert_eq!(r_pct.hits[0].topic_id, "n_zwjs");
    assert!(r_pct.hits[0].matched_by.contains(&MatchBy::Notes));

    let r_under = run_q("_");
    assert_eq!(r_under.total, 1);
    assert_eq!(r_under.hits[0].topic_id, "n_zwjs");

    // Negative: "中文" must NOT hit n_cross_field
    let r_zw = run_q("中文");
    assert!(!r_zw.hits.iter().any(|h| h.topic_id == "n_cross_field"));

    // Negative: out-of-order bigram "aba" must NOT hit "abxba"
    assert_eq!(run_q("aba").total, 0);

    // Negative: cross-label "qr" must NOT hit ["pq", "rs"]
    assert_eq!(run_q("qr").total, 0);

    let _ = std::fs::remove_dir_all(&ws);
}
