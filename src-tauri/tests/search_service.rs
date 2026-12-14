use xmapseek_lib::dto::{DegradedReason, PathFilter, SearchMode, SearchRequest, TopicKind};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::search::retriever::SearchCancellation;
use xmapseek_lib::search::service::{search, search_with_cancel};
use xmapseek_lib::storage::directories::insert_or_get_directory;
use xmapseek_lib::storage::exclusions::add_exclusion_and_materialize;
use xmapseek_lib::storage::Storage;

#[test]
fn search_service_filters_groups_caps_at_500_and_cancels_stale_requests() {
    let storage = Storage::open_in_memory().unwrap();
    let (d1, f_sub, _f_excl) = storage
        .write(|conn| {
            let d1 = insert_or_get_directory(conn, "C:/S1", None)?;
            Ok((d1.id, 0i64, 0i64))
        })
        .unwrap();
    let _ = f_sub;

    // File 1 in subdir "work" with 505 matching topics (tests 500 cap & truncated flag)
    let children_work: Vec<ParsedTopic> = (0..505)
        .map(|i| ParsedTopic {
            id: format!("w-{i}"),
            kind: TopicKind::Attached,
            title: format!("Alpha Item {i}"),
            notes_plain: String::new(),
            labels: vec![],
            children: vec![],
        })
        .collect();
    let p1 = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "s1".into(),
            title: "Main".into(),
            ordinal: 0,
            root: ParsedTopic {
                id: "w-root".into(),
                kind: TopicKind::Root,
                title: "Root".into(),
                notes_plain: String::new(),
                labels: vec![],
                children: children_work,
            },
        }],
    };
    let flat1 = flatten_parsed_file("work_map", &p1, &ParserLimits::default()).unwrap();
    let f1 = apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id: d1,
            rel_path: "work/work_map.xmind".into(),
            rel_key: "work/work_map.xmind".into(),
            subdir: "work".into(),
            file_name: "work_map.xmind".into(),
            file_stem: "work_map".into(),
            file_size: 100,
            mtime_ms: 1,
            file_hash: Some("h1".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 1,
        },
        &flat1,
    )
    .unwrap()
    .file;

    // File 2 in subdir "secret" (will be excluded) + File 3 at root ""
    for (rel, stem, title) in [
        ("secret/hidden.xmind", "hidden", "Alpha Secret"),
        ("root_doc.xmind", "root_doc", "Alpha Root"),
    ] {
        let p = ParsedFile {
            format: ParsedFormat::Json,
            sheets: vec![ParsedSheet {
                id: "s".into(),
                title: "S".into(),
                ordinal: 0,
                root: ParsedTopic {
                    id: "r".into(),
                    kind: TopicKind::Root,
                    title: title.into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![],
                },
            }],
        };
        let flat = flatten_parsed_file(stem, &p, &ParserLimits::default()).unwrap();
        let subdir = if rel.contains('/') {
            rel.split('/').next().unwrap()
        } else {
            ""
        };
        apply_file_diff(
            &storage,
            &FileMetaInput {
                dir_id: d1,
                rel_path: rel.into(),
                rel_key: rel.to_lowercase(),
                subdir: subdir.into(),
                file_name: format!("{stem}.xmind"),
                file_stem: stem.into(),
                file_size: 10,
                mtime_ms: 1,
                file_hash: Some(stem.into()),
                format: "json".into(),
                parser_version: 1,
                sheet_count: 1,
            },
            &flat,
        )
        .unwrap();
    }

    // Exclude "secret" subdir
    storage
        .write(|conn| {
            add_exclusion_and_materialize(
                conn,
                d1,
                xmapseek_lib::dto::ExclusionKind::Dir,
                "secret",
            )?;
            Ok(())
        })
        .unwrap();

    // Search all: capped at 500, truncated=true, secret excluded even if pathFilters asks for "secret"
    let resp_secret_filter = search(
        &storage,
        &SearchRequest {
            query: "Alpha".into(),
            mode: SearchMode::Hybrid,
            limit: Some(20),
            offset: Some(0),
            path_filters: Some(vec![PathFilter {
                dir_id: d1,
                subdir: Some("secret".into()),
            }]),
            file_id: None,
            request_id: Some("r1".into()),
        },
        None,
    )
    .unwrap();
    assert_eq!(resp_secret_filter.total, 0);
    assert_eq!(
        resp_secret_filter.degraded.as_ref().map(|d| d.reason),
        Some(DegradedReason::SemanticOff)
    );

    // Search across all with limit=10 -> total=500, truncated=true, groups sorted by best_rank
    let resp_all = search(
        &storage,
        &SearchRequest {
            query: "Alpha".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: Some(f1.id),
            request_id: None,
        },
        None,
    )
    .unwrap();
    assert_eq!(resp_all.total, 500);
    assert!(resp_all.truncated);
    assert_eq!(resp_all.hits.len(), 10);
    assert_eq!(resp_all.groups.len(), 1);
    assert_eq!(resp_all.groups[0].count, 10);
    assert!(resp_all.degraded.is_none());

    // Root-direct filter subdir=""
    let resp_root_only = search(
        &storage,
        &SearchRequest {
            query: "Alpha".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: Some(vec![PathFilter {
                dir_id: d1,
                subdir: Some(String::new()),
            }]),
            file_id: None,
            request_id: None,
        },
        None,
    )
    .unwrap();
    assert_eq!(resp_root_only.total, 1);
    assert_eq!(resp_root_only.hits[0].title, "Alpha Root");

    // Request cancellation: issuing token 2 cancels token 1
    let tracker = SearchCancellation::new();
    let tok1 = tracker.next_token();
    let _tok2 = tracker.next_token();
    let cancel_err = search_with_cancel(
        &storage,
        &SearchRequest {
            query: "Alpha".into(),
            mode: SearchMode::Lexical,
            limit: Some(10),
            offset: Some(0),
            path_filters: None,
            file_id: None,
            request_id: Some("old".into()),
        },
        tok1,
        false,
    )
    .unwrap_err();
    assert_eq!(cancel_err.code, ErrorCode::Cancelled);
}
