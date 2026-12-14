use xmapseek_lib::dto::TopicKind;
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFile, ParsedFormat, ParsedSheet, ParsedTopic};

fn sample_parsed(b_title: &str, b_notes: &str) -> ParsedFile {
    ParsedFile {
        format: ParsedFormat::Json,
        sheets: vec![ParsedSheet {
            id: "sheet-1".to_string(),
            title: "Main".to_string(),
            ordinal: 0,
            root: ParsedTopic {
                id: String::new(), // missing id -> synthetic ~0.0
                kind: TopicKind::Root,
                title: "A".to_string(),
                notes_plain: String::new(),
                labels: vec![],
                children: vec![ParsedTopic {
                    id: "dup".to_string(),
                    kind: TopicKind::Attached,
                    title: b_title.to_string(),
                    notes_plain: b_notes.to_string(),
                    labels: vec!["tag".to_string()],
                    children: vec![ParsedTopic {
                        id: "dup".to_string(), // duplicate id -> synthetic ~0.0.0.0
                        kind: TopicKind::Attached,
                        title: "C".to_string(),
                        notes_plain: String::new(),
                        labels: vec![],
                        children: vec![],
                    }],
                }],
            },
        }],
    }
}

#[test]
fn synthesizes_deterministic_ids_breadcrumbs_and_hashes() {
    let parsed = sample_parsed("B", "note-b");
    let flat = flatten_parsed_file("demo", &parsed, &ParserLimits::default()).unwrap();

    assert_eq!(flat.len(), 3);
    assert_eq!(flat[0].topic_id, "~0.0");
    assert_eq!(flat[1].topic_id, "dup");
    assert_eq!(flat[2].topic_id, "~0.0.0.0");
    assert_eq!(flat[2].parent_topic_id.as_deref(), Some("dup"));
    assert_eq!(flat[2].breadcrumb, "Main\x1FA\x1FB\x1FC");
    assert_eq!(flat[2].depth, 2);
    assert!(flat[1]
        .embed_text
        .starts_with("demo › Main › A › B\nnote-b\ntag"));
}

#[test]
fn embed_hash_changes_on_ancestor_rename_but_ignores_sibling_reorder() {
    let base = sample_parsed("B", "note-b");
    let base_flat = flatten_parsed_file("demo", &base, &ParserLimits::default()).unwrap();

    // Rename B's title -> both B and C change embed_hash, only B changes lex_hash
    let renamed_b = sample_parsed("B2", "note-b");
    let renamed_flat = flatten_parsed_file("demo", &renamed_b, &ParserLimits::default()).unwrap();
    assert_eq!(base_flat[0].embed_hash, renamed_flat[0].embed_hash);
    assert_ne!(base_flat[1].embed_hash, renamed_flat[1].embed_hash);
    assert_ne!(base_flat[2].embed_hash, renamed_flat[2].embed_hash);
    assert_ne!(base_flat[1].lex_hash, renamed_flat[1].lex_hash);
    assert_eq!(base_flat[2].lex_hash, renamed_flat[2].lex_hash);

    // Change only B's notes -> only B changes embed_hash, C stays unchanged
    let noted_b = sample_parsed("B", "note-b-edited");
    let noted_flat = flatten_parsed_file("demo", &noted_b, &ParserLimits::default()).unwrap();
    assert_ne!(base_flat[1].embed_hash, noted_flat[1].embed_hash);
    assert_eq!(base_flat[2].embed_hash, noted_flat[2].embed_hash);

    // File stem rename -> all nodes change embed_hash, zero nodes change lex_hash
    let file_renamed = flatten_parsed_file("demo-v2", &base, &ParserLimits::default()).unwrap();
    for i in 0..3 {
        assert_ne!(base_flat[i].embed_hash, file_renamed[i].embed_hash);
        assert_eq!(base_flat[i].lex_hash, file_renamed[i].lex_hash);
    }

    // Sibling reordering keeps embed_hash unchanged
    let mut tree_a = sample_parsed("B", "note-b");
    tree_a.sheets[0].root.children.push(ParsedTopic {
        id: "sib".to_string(),
        kind: TopicKind::Attached,
        title: "Sibling".to_string(),
        notes_plain: String::new(),
        labels: vec![],
        children: vec![],
    });
    let mut tree_b = tree_a.clone();
    tree_b.sheets[0].root.children.swap(0, 1);

    let flat_a = flatten_parsed_file("demo", &tree_a, &ParserLimits::default()).unwrap();
    let flat_b = flatten_parsed_file("demo", &tree_b, &ParserLimits::default()).unwrap();
    let hash_b_before = &flat_a
        .iter()
        .find(|t| t.topic_id == "dup")
        .unwrap()
        .embed_hash;
    let hash_b_after = &flat_b
        .iter()
        .find(|t| t.topic_id == "dup")
        .unwrap()
        .embed_hash;
    assert_eq!(hash_b_before, hash_b_after);
}

#[test]
fn skips_subtree_exceeding_max_depth_while_preserving_rest() {
    let limits = ParserLimits {
        max_topic_depth: 1,
        ..Default::default()
    };

    let parsed = sample_parsed("B", "");
    let flat = flatten_parsed_file("demo", &parsed, &limits).unwrap();
    assert_eq!(flat.len(), 2);
    assert_eq!(flat[0].title, "A");
    assert_eq!(flat[1].title, "B");
}
