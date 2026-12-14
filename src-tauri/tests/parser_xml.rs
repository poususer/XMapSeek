mod fixtures;

use fixtures::build_zip;
use xmapseek_lib::dto::TopicKind;
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::parser::{ParsedFormat, Parser, XmindParser};

#[test]
fn parses_xmind8_multi_sheet_xml_with_notes_labels_and_entities() {
    let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<xmap-content xmlns="urn:xmind:xmap:xmlns:content:2.0" xmlns:xhtml="http://www.w3.org/1999/xhtml" version="2.0">
  <sheet id="sheet-a">
    <title>Alpha Sheet</title>
    <topic id="root-a">
      <title>Alpha &amp; Omega</title>
      <notes><plain>Plain note A</plain></notes>
      <labels><label>tag1</label><label>tag2</label></labels>
      <children>
        <topics type="attached">
          <topic id="child-a1"><title>Attached 1</title></topic>
        </topics>
        <topics type="detached">
          <topic id="det-a1">
            <title>Detached 1</title>
            <notes><html><xhtml:p>Line 1</xhtml:p><xhtml:p>Line 2</xhtml:p></html></notes>
          </topic>
        </topics>
      </children>
    </topic>
  </sheet>
  <sheet id="sheet-b">
    <title>Beta Sheet</title>
    <topic id="root-b"><title>Beta Root</title></topic>
  </sheet>
</xmap-content>"#;

    let zip = build_zip(&[("content.xml", xml)]);
    let parsed = XmindParser::default().parse_bytes(&zip).unwrap();

    assert_eq!(parsed.format, ParsedFormat::Xml);
    assert_eq!(parsed.sheets.len(), 2);
    assert_eq!(parsed.sheets[0].title, "Alpha Sheet");
    assert_eq!(parsed.sheets[0].root.title, "Alpha & Omega");
    assert_eq!(parsed.sheets[0].root.notes_plain, "Plain note A");
    assert_eq!(parsed.sheets[0].root.labels, vec!["tag1", "tag2"]);
    assert_eq!(parsed.sheets[0].root.children.len(), 2);
    assert_eq!(parsed.sheets[0].root.children[0].kind, TopicKind::Attached);
    assert_eq!(parsed.sheets[0].root.children[1].kind, TopicKind::Detached);
    assert_eq!(
        parsed.sheets[0].root.children[1].notes_plain,
        "Line 1\nLine 2"
    );
    assert_eq!(parsed.sheets[1].title, "Beta Sheet");
    assert_eq!(parsed.sheets[1].root.title, "Beta Root");
}

#[test]
fn rejects_doctype_and_external_entity_in_xml() {
    let doctype_xml = br#"<?xml version="1.0"?>
<!DOCTYPE xmap-content [ <!ENTITY xxe SYSTEM "http://127.0.0.1:9999/secret"> ]>
<xmap-content><sheet id="s1"><title>S</title><topic id="r1"><title>&xxe;</title></topic></sheet></xmap-content>"#;

    let zip = build_zip(&[("content.xml", doctype_xml)]);
    let err = XmindParser::default().parse_bytes(&zip).unwrap_err();
    assert_eq!(err.code, ErrorCode::ParseFailed);

    let custom_entity_xml = br#"<?xml version="1.0"?>
<xmap-content><sheet id="s1"><title>S</title><topic id="r1"><title>&custom;</title></topic></sheet></xmap-content>"#;
    let zip2 = build_zip(&[("content.xml", custom_entity_xml)]);
    let err2 = XmindParser::default().parse_bytes(&zip2).unwrap_err();
    assert_eq!(err2.code, ErrorCode::ParseFailed);
}
