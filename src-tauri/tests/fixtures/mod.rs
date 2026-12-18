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

#[derive(Debug, Clone)]
pub struct FixtureTopic<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub notes: &'a str,
    pub labels: Vec<&'a str>,
    pub children: Vec<FixtureTopic<'a>>,
}

impl<'a> FixtureTopic<'a> {
    pub fn simple(id: &'a str, title: &'a str) -> Self {
        Self {
            id,
            title,
            notes: "",
            labels: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn with_children(
        id: &'a str,
        title: &'a str,
        notes: &'a str,
        labels: Vec<&'a str>,
        children: Vec<FixtureTopic<'a>>,
    ) -> Self {
        Self {
            id,
            title,
            notes,
            labels,
            children,
        }
    }

    fn to_json(&self) -> serde_json::Value {
        let children: Vec<serde_json::Value> = self.children.iter().map(Self::to_json).collect();
        let mut obj = serde_json::json!({
            "id": self.id,
            "title": self.title,
        });
        if !self.notes.is_empty() {
            obj["notes"] = serde_json::json!({ "plain": { "content": self.notes } });
        }
        if !self.labels.is_empty() {
            obj["labels"] = serde_json::json!(self.labels);
        }
        if !children.is_empty() {
            obj["children"] = serde_json::json!({ "attached": children });
        }
        obj
    }
}

pub fn build_xmind_json_bytes(sheets: &[(&str, &str, FixtureTopic<'_>)]) -> Vec<u8> {
    let sheet_vals: Vec<serde_json::Value> = sheets
        .iter()
        .map(|(sid, stitle, root)| {
            serde_json::json!({
                "id": sid,
                "title": stitle,
                "rootTopic": root.to_json()
            })
        })
        .collect();
    let json = serde_json::to_vec(&sheet_vals).unwrap();
    build_zip(&[("content.json", &json)])
}

pub fn write_xmind_file(path: &std::path::Path, sheets: &[(&str, &str, FixtureTopic<'_>)]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, build_xmind_json_bytes(sheets)).unwrap();
}

pub fn temp_workspace(prefix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("{prefix}_{nanos}_{seq}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
