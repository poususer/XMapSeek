mod fixtures;

use fixtures::{build_duplicate_content_json_zip, build_high_ratio_zip, build_zip};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{ParsedFormat, Parser, XmindParser};

#[test]
fn gate_g1_parser_security_and_priority() {
    let parser = XmindParser::default();
    let limits = ParserLimits::default();

    // 1. JSON + XML title conflict -> strictly picks JSON
    let json_conflict =
        br#"[{"id":"s1","title":"Main","rootTopic":{"id":"r1","title":"FromJSON"}}]"#;
    let xml_conflict = br#"<xmap-content><sheet id="s1"><title>Main</title><topic id="r1"><title>FromXML</title></topic></sheet></xmap-content>"#;
    let conflict_zip = build_zip(&[
        ("content.xml", xml_conflict),
        ("content.json", json_conflict),
    ]);
    let parsed_conflict = parser.parse_bytes(&conflict_zip).unwrap();
    assert_eq!(parsed_conflict.format, ParsedFormat::Json);
    assert_eq!(parsed_conflict.sheets[0].root.title, "FromJSON");

    // 2. Corrupt JSON + valid XML -> fails whole file, NEVER falls back to XML
    let bad_json_zip = build_zip(&[("content.xml", xml_conflict), ("content.json", b"{corrupt")]);
    let err_bad_json = parser.parse_bytes(&bad_json_zip).unwrap_err();
    assert_eq!(err_bad_json.code, ErrorCode::ParseFailed);

    // 3. XML-only multi-sheet with breadcrumbs, notes, and labels
    let multi_xml = br#"<xmap-content>
      <sheet id="s1"><title>S1</title><topic id="r1"><title>R1</title>
        <notes><plain>N1</plain></notes><labels><label>L1</label></labels>
        <children><topics type="attached"><topic id="c1"><title>C1</title></topic></topics></children>
      </topic></sheet>
      <sheet id="s2"><title>S2</title><topic id="r2"><title>R2</title></topic></sheet>
    </xmap-content>"#;
    let multi_zip = build_zip(&[("content.xml", multi_xml)]);
    let parsed_multi = parser.parse_bytes(&multi_zip).unwrap();
    let flat_multi = flatten_parsed_file("legacy", &parsed_multi, &limits).unwrap();
    assert_eq!(flat_multi.len(), 3);
    assert_eq!(flat_multi[1].breadcrumb, "S1\x1FR1\x1FC1");
    assert_eq!(flat_multi[0].notes_plain, "N1");
    assert_eq!(flat_multi[0].labels, vec!["L1"]);

    // 4. Duplicate entries rejected
    let dup_zip = build_duplicate_content_json_zip(json_conflict, json_conflict);
    assert_eq!(
        parser.parse_bytes(&dup_zip).unwrap_err().code,
        ErrorCode::ParseFailed
    );

    // 5. High compression ratio Zip Bomb rejected in memory
    let bomb_zip = build_high_ratio_zip("content.json", 512 * 1024);
    assert_eq!(
        parser.parse_bytes(&bomb_zip).unwrap_err().code,
        ErrorCode::ArchiveLimit
    );

    // 6. DOCTYPE / external entity rejected
    let xxe_zip = build_zip(&[(
        "content.xml",
        br#"<!DOCTYPE x [<!ENTITY e SYSTEM "file:///C:/Windows/win.ini">]><xmap-content><sheet id="s1"><topic id="r1"><title>&e;</title></topic></sheet></xmap-content>"#,
    )]);
    assert_eq!(
        parser.parse_bytes(&xxe_zip).unwrap_err().code,
        ErrorCode::ParseFailed
    );

    // 7. Subsequent valid archive still parses cleanly
    let ok_zip = build_zip(&[("content.json", json_conflict)]);
    assert!(parser.parse_bytes(&ok_zip).is_ok());
}
