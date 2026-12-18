pub mod flatten;
pub mod json;
pub mod limits;
pub mod xml;

use std::collections::HashSet;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;
use std::time::Instant;

use zip::ZipArchive;

use crate::dto::TopicKind;
use crate::error::{AppError, ErrorCode};
use crate::parser::limits::{
    read_bounded_entry, scan_central_directory, validate_entry_name, ParserLimits,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedFormat {
    Json,
    Xml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTopic {
    pub id: String,
    pub kind: TopicKind,
    pub title: String,
    pub notes_plain: String,
    pub labels: Vec<String>,
    pub children: Vec<ParsedTopic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSheet {
    pub id: String,
    pub title: String,
    pub ordinal: usize,
    pub root: ParsedTopic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFile {
    pub format: ParsedFormat,
    pub sheets: Vec<ParsedSheet>,
}

pub trait Parser {
    fn parse_file(&self, path: &Path) -> Result<ParsedFile, AppError>;
    fn parse_bytes(&self, bytes: &[u8]) -> Result<ParsedFile, AppError>;
}

#[derive(Debug, Clone, Default)]
pub struct XmindParser {
    pub limits: ParserLimits,
}

impl XmindParser {
    pub fn with_limits(limits: ParserLimits) -> Self {
        Self { limits }
    }

    pub fn parse_reader<R: Read + Seek>(
        &self,
        mut reader: R,
        archive_len: u64,
    ) -> Result<ParsedFile, AppError> {
        let started_at = Instant::now();
        if archive_len > self.limits.max_archive_bytes {
            return Err(AppError::new(
                ErrorCode::ArchiveLimit,
                "Archive file size exceeds limit",
            ));
        }

        scan_central_directory(&mut reader, archive_len, &self.limits)?;

        let mut archive = ZipArchive::new(reader).map_err(|_| {
            AppError::new(
                ErrorCode::UnsupportedFormat,
                "Invalid or corrupt ZIP archive",
            )
        })?;

        if archive.len() > self.limits.max_zip_entries {
            return Err(AppError::new(
                ErrorCode::ArchiveLimit,
                "ZIP entry count exceeds limit",
            ));
        }

        let mut seen_names = HashSet::with_capacity(archive.len());
        let mut content_json_idx: Option<usize> = None;
        let mut content_xml_idx: Option<usize> = None;

        for idx in 0..archive.len() {
            let name = archive
                .name_for_index(idx)
                .ok_or_else(|| AppError::new(ErrorCode::ParseFailed, "Unreadable ZIP entry name"))?
                .to_string();

            validate_entry_name(&name)?;
            if !seen_names.insert(name.clone()) {
                return Err(AppError::new(
                    ErrorCode::ParseFailed,
                    "Duplicate ZIP entry detected",
                ));
            }

            if name == "content.json" {
                content_json_idx = Some(idx);
            } else if name == "content.xml" {
                content_xml_idx = Some(idx);
            }
        }

        // Strict format selection: root `content.json` strictly supersedes `content.xml`,
        // with NO fallback to `content.xml` on corrupt or unsupported `content.json`.
        if let Some(idx) = content_json_idx {
            let entry = archive.by_index(idx).map_err(|_| {
                AppError::new(ErrorCode::ParseFailed, "Failed to open content.json")
            })?;
            let bytes = read_bounded_entry(entry, &self.limits, started_at)?;
            let (format, sheets) = json::parse_content_json(&bytes, &self.limits, started_at)?;
            return Ok(ParsedFile { format, sheets });
        }

        if let Some(idx) = content_xml_idx {
            let entry = archive
                .by_index(idx)
                .map_err(|_| AppError::new(ErrorCode::ParseFailed, "Failed to open content.xml"))?;
            let bytes = read_bounded_entry(entry, &self.limits, started_at)?;
            let (format, sheets) = xml::parse_content_xml(&bytes, &self.limits, started_at)?;
            return Ok(ParsedFile { format, sheets });
        }

        Err(AppError::new(
            ErrorCode::UnsupportedFormat,
            "Archive missing root content.json and content.xml",
        ))
    }
}

impl Parser for XmindParser {
    fn parse_file(&self, path: &Path) -> Result<ParsedFile, AppError> {
        let meta = std::fs::metadata(path)?;
        let len = meta.len();
        if len > self.limits.max_archive_bytes {
            return Err(AppError::new(
                ErrorCode::ArchiveLimit,
                "Archive file size exceeds limit",
            ));
        }
        let file = File::open(path)?;
        self.parse_reader(file, len)
    }

    fn parse_bytes(&self, bytes: &[u8]) -> Result<ParsedFile, AppError> {
        self.parse_reader(Cursor::new(bytes), bytes.len() as u64)
    }
}
