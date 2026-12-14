mod fixtures;

use fixtures::{build_duplicate_content_json_zip, build_high_ratio_zip, build_zip};
use xmapseek_lib::error::ErrorCode;
use xmapseek_lib::parser::limits::{
    ParserLimits, MAX_ARCHIVE_BYTES, MAX_CONCURRENT_PARSES, MAX_ENTRY_UNCOMPRESSED_BYTES,
    MAX_INFLATION_RATIO, MAX_PARSE_WALL_MS, MAX_TOPICS_PER_FILE, MAX_TOPIC_DEPTH, MAX_ZIP_ENTRIES,
};
use xmapseek_lib::parser::{Parser, XmindParser};

#[test]
fn default_budget_constants_match_design_spec() {
    assert_eq!(MAX_ARCHIVE_BYTES, 512 * 1024 * 1024);
    assert_eq!(MAX_ZIP_ENTRIES, 10_000);
    assert_eq!(MAX_ENTRY_UNCOMPRESSED_BYTES, 64 * 1024 * 1024);
    assert_eq!(MAX_INFLATION_RATIO, 200);
    assert_eq!(MAX_TOPICS_PER_FILE, 100_000);
    assert_eq!(MAX_TOPIC_DEPTH, 128);
    assert_eq!(MAX_PARSE_WALL_MS, 10_000);
    assert_eq!(MAX_CONCURRENT_PARSES, 2);
}

#[test]
fn rejects_missing_root_entries_and_nested_only() {
    let zip = build_zip(&[("nested/content.json", b"[]"), ("meta.json", b"{}")]);
    let parser = XmindParser::default();
    let err = parser.parse_bytes(&zip).unwrap_err();
    assert_eq!(err.code, ErrorCode::UnsupportedFormat);
}

#[test]
fn rejects_path_traversal_and_duplicate_entries() {
    let traversal = build_zip(&[("../evil.txt", b"x"), ("content.json", b"[]")]);
    let parser = XmindParser::default();
    let err = parser.parse_bytes(&traversal).unwrap_err();
    assert_eq!(err.code, ErrorCode::ArchiveLimit);

    let dup = build_duplicate_content_json_zip(
        b"[{\"id\":\"s1\",\"rootTopic\":{\"id\":\"r1\",\"title\":\"A\"}}]",
        b"[{\"id\":\"s1\",\"rootTopic\":{\"id\":\"r1\",\"title\":\"B\"}}]",
    );
    let err_dup = parser.parse_bytes(&dup).unwrap_err();
    assert_eq!(err_dup.code, ErrorCode::ParseFailed);
}

#[test]
fn rejects_entry_exceeding_uncompressed_limit_and_inflation_ratio() {
    let limits = ParserLimits {
        max_entry_uncompressed_bytes: 512,
        ..Default::default()
    };
    let parser = XmindParser::with_limits(limits);

    let oversized_json = format!(
        "[{{\"id\":\"s1\",\"rootTopic\":{{\"id\":\"r1\",\"title\":\"{}\"}}}}]",
        "x".repeat(1024)
    );
    let zip = build_zip(&[("content.json", oversized_json.as_bytes())]);
    let err = parser.parse_bytes(&zip).unwrap_err();
    assert_eq!(err.code, ErrorCode::ArchiveLimit);

    // High compression ratio bomb (1 MiB of spaces deflates to ~1 KiB => ratio > 900 > 200)
    let bomb = build_high_ratio_zip("content.json", 1024 * 1024);
    let default_parser = XmindParser::default();
    let err_bomb = default_parser.parse_bytes(&bomb).unwrap_err();
    assert_eq!(err_bomb.code, ErrorCode::ArchiveLimit);
}

#[test]
fn rejects_too_many_zip_entries() {
    let limits = ParserLimits {
        max_zip_entries: 3,
        ..Default::default()
    };
    let parser = XmindParser::with_limits(limits);

    let zip = build_zip(&[
        ("a.txt", b"1"),
        ("b.txt", b"2"),
        ("c.txt", b"3"),
        ("content.json", b"[]"),
    ]);
    let err = parser.parse_bytes(&zip).unwrap_err();
    assert_eq!(err.code, ErrorCode::ArchiveLimit);
}
