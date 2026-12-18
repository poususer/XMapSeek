use xmapseek_lib::search::lexical::encode::{
    build_fts_match_expr, build_topic_lex_and_fts, encode_query_terms, CHANNEL_LABELS,
    CHANNEL_NOTES, CHANNEL_PINYIN_FULL, CHANNEL_PINYIN_INIT, CHANNEL_TITLE,
};
use xmapseek_lib::search::lexical::fold::{find_utf16_ranges, fold_text};
use xmapseek_lib::search::lexical::pinyin::title_to_pinyin;

#[test]
fn fold_nfkc_lowercase_and_utf16_ranges() {
    assert_eq!(fold_text("ＦａｓｔＡＰＩ"), "fastapi");
    assert_eq!(fold_text("中文检索"), "中文检索");

    // Emoji surrogate pair (2 UTF-16 code units) before ASCII word
    let ranges = find_utf16_ranges("🚀FastAPI", "stap");
    assert_eq!(ranges, vec![[4, 8]]);

    let fullwidth_ranges = find_utf16_ranges("ＦａｓｔＡＰＩ", "stap");
    assert_eq!(fullwidth_ranges, vec![[2, 6]]);
}

#[test]
fn pinyin_phrase_first_and_initials_match_spec() {
    let zw = title_to_pinyin("中文检索");
    assert_eq!(zw.full, "zhongwenjiansuo");
    assert_eq!(zw.initials, "zwjs");

    let cq = title_to_pinyin("重庆");
    assert_eq!(cq.full, "chongqing");
    assert_eq!(cq.initials, "cq");

    let swdt = title_to_pinyin("思维导图");
    assert_eq!(swdt.full, "siweidaotu");
    assert_eq!(swdt.initials, "swdt");

    // ü -> v
    let lv = title_to_pinyin("旅游攻略");
    assert!(lv.full.starts_with("lv"));
    assert_eq!(lv.initials, "lygl");
}

#[test]
fn encodes_unigram_bigram_pure_ascii_terms_across_channels() {
    let (lex, terms) = build_topic_lex_and_fts(
        1,
        "中文检索",
        "FastAPI 100% _test_",
        &["ab".to_string(), "cd".to_string()],
    );

    assert_eq!(lex.title_fold, "中文检索");
    assert_eq!(lex.notes_fold, "fastapi 100% _test_");
    assert_eq!(lex.pinyin_full, "zhongwenjiansuo");
    assert_eq!(lex.pinyin_init, "zwjs");

    // All FTS5 terms must be pure ASCII [a-z0-9]
    assert!(terms.split_whitespace().all(|t| !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())));

    // Check title terms: '中'(004e2d), '文'(006587), bigram(004e2d006587)
    assert!(terms.contains("t004e2d"));
    assert!(terms.contains("t006587"));
    assert!(terms.contains("t004e2d006587"));

    // Cross-label boundary ('b' + 'c') must NOT exist in label terms
    let bc_label_term = encode_query_terms(CHANNEL_LABELS, "bc");
    assert_eq!(bc_label_term, vec!["l000062000063".to_string()]);
    assert!(!terms.contains("l000062000063"));

    // Query encoding: 1 char -> unigram, >=2 chars -> bigrams AND
    assert_eq!(encode_query_terms(CHANNEL_TITLE, "中"), vec!["t004e2d"]);
    let q_terms = encode_query_terms(CHANNEL_NOTES, "100%");
    assert_eq!(q_terms.len(), 3);
    assert!(build_fts_match_expr(&q_terms).unwrap().contains(" AND "));

    // Pinyin query encoding
    assert_eq!(encode_query_terms(CHANNEL_PINYIN_FULL, "zhongwen").len(), 7);
    assert_eq!(
        encode_query_terms(CHANNEL_PINYIN_INIT, "zw"),
        vec!["i00007a000077"]
    );
}
