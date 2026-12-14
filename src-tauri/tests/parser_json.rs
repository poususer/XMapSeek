mod fixtures;

use fixtures::build_zip;
use xmapseek_lib::dto::TopicKind;
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::parser::{ParsedFormat, Parser, XmindParser};

#[test]
fn content_json_strictly_supersedes_content_xml_and_never_falls_back() {
    let json_bytes = br#"[{
        "id": "s1",
        "title": "JSON Sheet",
        "rootTopic": {
            "id": "r1",
            "title": "JSON Root",
            "notes": { "plain": { "content": "Plain note" } },
            "labels": ["l1", "l2"],
            "children": {
                "attached": [{ "id": "a1", "title": "Attached" }],
                "detached": [{ "id": "d1", "title": "Detached" }]
            }
        }
    }]"#;

    let valid_xml = br#"<xmap-content><sheet id="xs"><title>XML Sheet</title><topic id="xr"><title>XML Root</title></topic></sheet></xmap-content>"#;

    // Put content.xml FIRST in archive order to verify selection does not depend on entry order
    let both_zip = build_zip(&[("content.xml", valid_xml), ("content.json", json_bytes)]);
    let parser = XmindParser::default();
    let parsed = parser.parse_bytes(&both_zip).unwrap();

    assert_eq!(parsed.format, ParsedFormat::Json);
    assert_eq!(parsed.sheets.len(), 1);
    assert_eq!(parsed.sheets[0].root.title, "JSON Root");
    assert_eq!(parsed.sheets[0].root.notes_plain, "Plain note");
    assert_eq!(parsed.sheets[0].root.labels, vec!["l1", "l2"]);
    assert_eq!(parsed.sheets[0].root.children.len(), 2);
    assert_eq!(parsed.sheets[0].root.children[0].kind, TopicKind::Attached);
    assert_eq!(parsed.sheets[0].root.children[1].kind, TopicKind::Detached);

    // Corrupt content.json MUST fail and NEVER fall back to valid content.xml
    let corrupt_json_zip = build_zip(&[("content.xml", valid_xml), ("content.json", b"{not-json")]);
    let err = parser.parse_bytes(&corrupt_json_zip).unwrap_err();
    assert_eq!(err.code, ErrorCode::ParseFailed);

    // Empty content.json MUST also fail without falling back
    let empty_json_zip = build_zip(&[("content.xml", valid_xml), ("content.json", b"")]);
    let err_empty = parser.parse_bytes(&empty_json_zip).unwrap_err();
    assert_eq!(err_empty.code, ErrorCode::ParseFailed);
}

#[test]
fn json_extracts_html_notes_fallback_and_ignores_unknown_fields() {
    let json_bytes = br#"[{
        "id": "s1",
        "title": "Main",
        "unknownTopField": 123,
        "rootTopic": {
            "id": "r1",
            "title": "Root",
            "notes": {
                "realHTML": { "content": "<p>First &amp; Second</p><p>Line 2<br/>Line 3</p>" }
            },
            "children": {
                "callout": [{ "id": "c1", "title": "Callout" }]
            }
        }
    }]"#;

    let zip = build_zip(&[("content.json", json_bytes)]);
    let parsed = XmindParser::default().parse_bytes(&zip).unwrap();
    assert_eq!(
        parsed.sheets[0].root.notes_plain,
        "First & Second\nLine 2\nLine 3"
    );
    assert_eq!(parsed.sheets[0].root.children.len(), 1);
    assert_eq!(parsed.sheets[0].root.children[0].title, "Callout");
}
