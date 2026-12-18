use xmapseek_lib::dto::{DirectoryState, ExclusionKind, TopicKind};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::library::diff::{apply_file_diff, FileMetaInput};
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};
use xmapseek_lib::storage::directories::{insert_or_get_directory, set_directory_state};
use xmapseek_lib::storage::exclusions::{
    add_exclusion_and_materialize, remove_exclusion_and_materialize,
};
use xmapseek_lib::storage::queries::{get_local_tree, get_outline};
use xmapseek_lib::storage::Storage;

#[test]
fn local_tree_and_outline_preserve_order_and_reject_excluded_or_offline() {
    let storage = Storage::open_in_memory().unwrap();
    let dir_id = storage
        .write(|conn| {
            let d = insert_or_get_directory(conn, "C:/Tree", None)?;
            set_directory_state(conn, d.id, DirectoryState::Watching)?;
            Ok(d.id)
        })
        .unwrap();

    let parsed = ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![
            ParsedSheet {
                id: "s1".into(),
                title: "Sheet One".into(),
                ordinal: 0,
                root: ParsedTopic {
                    id: "r1".into(),
                    kind: TopicKind::Root,
                    title: "Root 1".into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![
                        ParsedTopic {
                            id: "c1".into(),
                            kind: TopicKind::Attached,
                            title: "Child 1".into(),
                            notes_plain: "n1".into(),
                            labels: vec!["l1".into()],
                            children: vec![ParsedTopic {
                                id: "gc1".into(),
                                kind: TopicKind::Attached,
                                title: "Grandchild".into(),
                                notes_plain: String::new(),
                                labels: vec![],
                                children: vec![],
                            }],
                        },
                        ParsedTopic {
                            id: "c2".into(),
                            kind: TopicKind::Attached,
                            title: "Child 2".into(),
                            notes_plain: String::new(),
                            labels: vec![],
                            children: vec![],
                        },
                        ParsedTopic {
                            id: "c3".into(),
                            kind: TopicKind::Attached,
                            title: "Child 3".into(),
                            notes_plain: String::new(),
                            labels: vec![],
                            children: vec![],
                        },
                    ],
                },
            },
            ParsedSheet {
                id: "s2".into(),
                title: "Sheet Two".into(),
                ordinal: 1,
                root: ParsedTopic {
                    id: "r2".into(),
                    kind: TopicKind::Root,
                    title: "Root 2".into(),
                    notes_plain: String::new(),
                    labels: vec![],
                    children: vec![],
                },
            },
        ],
    };

    let flat = flatten_parsed_file("tree_map", &parsed, &ParserLimits::default()).unwrap();
    let file = apply_file_diff(
        &storage,
        &FileMetaInput {
            dir_id,
            rel_path: "sub/tree_map.xmind".into(),
            rel_key: "sub/tree_map.xmind".into(),
            subdir: "sub".into(),
            file_name: "tree_map.xmind".into(),
            file_stem: "tree_map".into(),
            file_size: 20,
            mtime_ms: 1,
            file_hash: Some("h1".into()),
            format: "json".into(),
            parser_version: 1,
            sheet_count: 2,
        },
        &flat,
    )
    .unwrap()
    .file;

    // LocalTree around c1 with sibling_limit=1
    let lt = storage
        .read(|conn| get_local_tree(conn, file.id, "c1", Some(1)))
        .unwrap();
    assert_eq!(lt.file_rev, 1);
    assert_eq!(lt.path.len(), 3);
    assert_eq!(lt.path[0].topic_id, None);
    assert_eq!(lt.path[0].title, "Sheet One");
    assert_eq!(lt.path[1].topic_id.as_deref(), Some("r1"));
    assert_eq!(lt.path[2].topic_id.as_deref(), Some("c1"));
    assert_eq!(lt.parent.as_ref().unwrap().topic_id, "r1");
    assert!(lt.focus.has_children);
    assert_eq!(lt.siblings.len(), 1);
    assert_eq!(lt.siblings[0].topic_id, "c2");
    assert_eq!(lt.children.len(), 1);
    assert_eq!(lt.children[0].topic_id, "gc1");

    // Outline across both sheets in pre-order
    let outline = storage.read(|conn| get_outline(conn, file.id)).unwrap();
    assert_eq!(outline.file_rev, 1);
    assert_eq!(outline.sheets.len(), 2);
    let node_ids: Vec<&str> = outline.nodes.iter().map(|n| n.topic_id.as_str()).collect();
    assert_eq!(node_ids, vec!["r1", "c1", "gc1", "c2", "c3", "r2"]);

    // Excluded -> NOT_FOUND
    let ex = storage
        .write(|conn| add_exclusion_and_materialize(conn, dir_id, ExclusionKind::Dir, "sub"))
        .unwrap();
    assert_eq!(
        storage
            .read(|conn| get_local_tree(conn, file.id, "c1", None))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        storage
            .read(|conn| get_outline(conn, file.id))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );

    // Restore exclusion -> visible again
    storage
        .write(|conn| remove_exclusion_and_materialize(conn, ex.id))
        .unwrap();
    assert!(storage.read(|conn| get_outline(conn, file.id)).is_ok());

    // Offline directory -> NOT_FOUND
    storage
        .write(|conn| {
            set_directory_state(conn, dir_id, DirectoryState::Offline)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        storage
            .read(|conn| get_local_tree(conn, file.id, "c1", None))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        storage
            .read(|conn| get_outline(conn, file.id))
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}
