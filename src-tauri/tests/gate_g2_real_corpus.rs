use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

use xmapseek_lib::parser::flatten::flatten_parsed_file;
use xmapseek_lib::parser::limits::ParserLimits;
use xmapseek_lib::parser::{Parser, XmindParser};

fn collect_xmind_files(root: &Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(root).expect("read corpus dir");
    for entry in entries {
        let entry = entry.expect("read corpus entry");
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
    assert!(
        files.len() >= 59,
        "Expected at least 59 .xmind files, found {}",
        files.len()
    );

    let before_hashes: Vec<[u8; 32]> = files.iter().map(|p| sha256_file(p)).collect();

    let parser = XmindParser::default();
    let limits = ParserLimits::default();
    let mut total_topics = 0usize;
    let mut total_sheets = 0usize;

    for (index, path) in files.iter().enumerate() {
        let file_number = index + 1;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown");
        let parsed = parser
            .parse_file(path)
            .unwrap_or_else(|_| panic!("Failed to parse corpus file #{file_number}"));
        assert!(
            !parsed.sheets.is_empty(),
            "Corpus file #{file_number} has no sheets"
        );
        let flat = flatten_parsed_file(stem, &parsed, &limits)
            .unwrap_or_else(|_| panic!("Failed to flatten corpus file #{file_number}"));
        assert!(
            flat.len() >= parsed.sheets.len(),
            "Corpus file #{file_number} has fewer topics than sheets"
        );
        total_sheets += parsed.sheets.len();
        total_topics += flat.len();
    }

    let mut after_files = Vec::new();
    collect_xmind_files(&corpus_root, &mut after_files);
    after_files.sort();
    assert!(files == after_files, "The corpus file list changed");
    let after_hashes: Vec<[u8; 32]> = after_files.iter().map(|p| sha256_file(p)).collect();
    assert!(
        before_hashes == after_hashes,
        "Source .xmind hashes changed"
    );

    println!(
        "G2 real corpus smoke passed: files={}, sheets={}, topics={}, SHA-256 unchanged",
        files.len(),
        total_sheets,
        total_topics
    );
}
