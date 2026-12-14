use xmapseek_lib::dto::{MatchBy, TopicKind};
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::lexical::query::LexicalRetriever;
use xmapseek_lib::search::retriever::{Retriever, ScopedQuery};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::Storage;

fn seed_topics(storage: &Storage) {
    let dir_id = storage
        .write(|conn| Ok(insert_or_get_directory(conn, "C:/Lex", None)?.id))
        .unwrap();

    let root = ParsedTopic {
        id: "r".into(),
        kind: TopicKind::Root,
        title: "中文".into(),
        notes_plain: "notes with % and _ literal".into(),
        labels: vec!["tag".into()],
        children: vec![
            ParsedTopic {
                id: "t-sub".into(),
                kind: TopicKind::Attached,
                title: "高级中文检索指南".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
            ParsedTopic {
                id: "t-lbl".into(),
                kind: TopicKind::Attached,
                title: "标签节点".into(),
                notes_plain: String::new(),
                labels: vec!["中文".into()],
                children: vec![],
            },
            ParsedTopic {
                id: "t-note".into(),
                kind: TopicKind::Attached,
                title: "备注节点".into(),
                notes_plain: "这里包含中文内容".into(),
                labels: vec![],
                children: vec![],
            },
            ParsedTopic {
                id: "t-false-bigram".into(),
                kind: TopicKind::Attached,
                title: "abxba".into(), // contains bigrams ab & ba, but NOT substring "aba"!
                notes_plain: String::new(),
                labels: vec![],
                children: vec![],
            },
            ParsedTopic {
                id: "t-cross-field".into(),
                kind: TopicKind::Attached,
                title: "中".into(),
                notes_plain: "文".into(), // cross-field must NOT match "中文"
                labels: vec![],
                children: vec![],
            },
        ],
    };

    let parsed = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root,
        }],
    };
    let flat = flatten_parsed_file("lex", &parsed, &ParserLimits::default()).unwrap();
    apply_file_diff(
        storage,
        &FileMetaInput {
            dir_id,
            rel_path: "lex.xmind".into(),
            rel_key: "lex.xmind".into(),
            subdir: String::new(),
            file_name: "lex.xmind".into(),
            file_stem: "lex".into(),
            file_size: 10,
            mtime_ms: 1,
            file_hash: Some("h".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat,
    )
    .unwrap();
}

#[test]
fn lexical_retriever_verifies_substrings_ranks_tiers_and_handles_fallback() {
    let storage = Storage::open_in_memory().unwrap();
    seed_topics(&storage);

    // Tiered ranking: exact ("中文") > substring ("高级中文检索指南") > label > notes
    let hits = storage
        .read(|conn| LexicalRetriever::new(conn).retrieve(&ScopedQuery::new("中文")))
        .unwrap();
    let ids: Vec<&str> = hits.iter().map(|h| h.topic_id.as_str()).collect();
    assert_eq!(ids, vec!["r", "t-sub", "t-lbl", "t-note"]);
    assert_eq!(hits[0].matched_by, vec![MatchBy::Exact]);
    assert_eq!(hits[1].matched_by, vec![MatchBy::Substring]);
    assert_eq!(hits[2].matched_by, vec![MatchBy::Label]);
    assert_eq!(hits[3].matched_by, vec![MatchBy::Notes]);
    assert!(!ids.contains(&"t-cross-field"));

    // Out-of-order bigram false positive ("aba" on "abxba") must be rejected!
    let aba_hits = storage
        .read(|conn| LexicalRetriever::new(conn).retrieve(&ScopedQuery::new("aba")))
        .unwrap();
    assert!(aba_hits.is_empty());

    // Literal '%' and '_' must match only literal characters, NOT act as SQL wildcards
    let pct_hits = storage
        .read(|conn| LexicalRetriever::new(conn).retrieve(&ScopedQuery::new("%")))
        .unwrap();
    assert_eq!(pct_hits.len(), 1);
    assert_eq!(pct_hits[0].topic_id, "r");

    // Empty FTS5 fallback: clearing topics_fts still finds results via degraded sequential scan
    storage
        .write(|conn| {
            conn.execute("DELETE FROM topics_fts", [])?;
            Ok(())
        })
        .unwrap();
    let degraded = storage
        .read(|conn| LexicalRetriever::new(conn).retrieve_detailed(&ScopedQuery::new("中文")))
        .unwrap();
    assert!(degraded.degraded_fallback);
    assert_eq!(degraded.nodes.len(), 4);
}
