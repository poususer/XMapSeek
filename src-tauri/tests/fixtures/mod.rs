#![allow(dead_code)]

use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let buf = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(buf);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in entries {
        writer.start_file(*name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

pub fn build_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let buf = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(buf);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, data) in entries {
        writer.start_file(*name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

pub fn build_high_ratio_zip(entry_name: &str, zero_len: usize) -> Vec<u8> {
    let payload = vec![b' '; zero_len];
    build_zip(&[(entry_name, &payload)])
}

/// Builds a ZIP archive containing duplicate `content.json` entries by writing
/// `content.json` and `content.xson` and patching the second name in headers.
pub fn build_duplicate_content_json_zip(first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut bytes = build_zip(&[("content.json", first), ("content.xson", second)]);
    let needle = b"content.xson";
    let replacement = b"content.json";
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            bytes[i..i + needle.len()].copy_from_slice(replacement);
            i += needle.len();
        } else {
            i += 1;
        }
    }
    bytes
}
