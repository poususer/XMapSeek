use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{Parser, XmindParser};

fn collect_xmind_files(root: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(root).expect("read corpus dir");
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_xmind_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("xmind"))
        {
            out.push(path);
        }
    }
}

fn sha256_file(path: &Path) -> [u8; 32] {
    let bytes = fs::read(path).expect("read file for hash");
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    hasher.finalize().into()
}

#[test]
#[ignore = "Requires local real corpus directory (set XMS_REAL_CORPUS or C:\\xmind_doc)"]
fn gate_g2_real_corpus_readonly_smoke() {
    let corpus_root = std::env::var("XMS_REAL_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\xmind_doc"));
    assert!(
        corpus_root.exists(),
        "Corpus directory does not exist: {}",
        corpus_root.display()
    );

    let mut files = Vec::new();
    collect_xmind_files(&corpus_root, &mut files);
    files.sort();
    assert_eq!(
        files.len(),
        59,
        "Expected 59 .xmind files in {}",
        corpus_root.display()
    );

    let before_hashes: Vec<[u8; 32]> = files.iter().map(|p| sha256_file(p)).collect();

    let parser = XmindParser::default();
    let limits = ParserLimits::default();
    let mut total_topics = 0usize;
    let mut total_sheets = 0usize;

    for path in &files {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        let parsed = parser
            .parse_file(path)
            .unwrap_or_else(|err| panic!("Failed to parse {}: {}", path.display(), err));
        assert!(
            !parsed.sheets.is_empty(),
            "Parsed 0 sheets for {}",
            path.display()
        );
        let flat = flatten_parsed_file(stem, &parsed, &limits)
            .unwrap_or_else(|err| panic!("Failed to flatten {}: {}", path.display(), err));
        assert!(
            !flat.is_empty(),
            "Flattened 0 topics for {}",
            path.display()
        );
        total_sheets += parsed.sheets.len();
        total_topics += flat.len();
    }

    let after_hashes: Vec<[u8; 32]> = files.iter().map(|p| sha256_file(p)).collect();
    assert_eq!(
        before_hashes, after_hashes,
        "Source .xmind files were unexpectedly modified!"
    );

    println!(
        "G2 real corpus smoke passed: files={}, sheets={}, topics={}",
        files.len(),
        total_sheets,
        total_topics
    );
}
