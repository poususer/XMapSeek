use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

use zip::read::ZipFile;

use crate::error::{AppError, ErrorCode};

pub const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_ENTRY_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_INFLATION_RATIO: u64 = 200;
pub const MAX_TOPICS_PER_FILE: usize = 100_000;
pub const MAX_TOPIC_DEPTH: usize = 128;
pub const MAX_PARSE_WALL_MS: u64 = 10_000;
pub const MAX_CONCURRENT_PARSES: usize = 2;

#[derive(Debug, Clone, Copy)]
pub struct ParserLimits {
    pub max_archive_bytes: u64,
    pub max_zip_entries: usize,
    pub max_entry_uncompressed_bytes: u64,
    pub max_inflation_ratio: u64,
    pub max_topics_per_file: usize,
    pub max_topic_depth: usize,
    pub max_parse_wall_ms: u64,
}

impl Default for ParserLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: MAX_ARCHIVE_BYTES,
            max_zip_entries: MAX_ZIP_ENTRIES,
            max_entry_uncompressed_bytes: MAX_ENTRY_UNCOMPRESSED_BYTES,
            max_inflation_ratio: MAX_INFLATION_RATIO,
            max_topics_per_file: MAX_TOPICS_PER_FILE,
            max_topic_depth: MAX_TOPIC_DEPTH,
            max_parse_wall_ms: MAX_PARSE_WALL_MS,
        }
    }
}

pub fn check_wall_clock(started_at: Instant, limits: &ParserLimits) -> Result<(), AppError> {
    if started_at.elapsed() > Duration::from_millis(limits.max_parse_wall_ms) {
        return Err(AppError::new(
            ErrorCode::Timeout,
            "Archive parsing exceeded wall-clock budget",
        ));
    }
    Ok(())
}

/// Validates ZIP entry path safety (rejects traversal, drive letters, leading slashes, NUL bytes).
pub fn validate_entry_name(name: &str) -> Result<(), AppError> {
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains(':')
        || name.split(['/', '\\']).any(|seg| seg == "..")
    {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "Unsafe ZIP entry path rejected",
        ));
    }
    Ok(())
}

/// Streams a single ZIP entry into memory with `Read::take(limit + 1)` and continuous
/// inflation-ratio & wall-clock verification without trusting declared metadata.
pub fn read_bounded_entry<R: Read>(
    entry: ZipFile<'_, R>,
    limits: &ParserLimits,
    started_at: Instant,
) -> Result<Vec<u8>, AppError> {
    if entry.encrypted() {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "Encrypted ZIP entries are not supported",
        ));
    }

    let declared_size = entry.size();
    let compressed_size = entry.compressed_size();

    if declared_size > limits.max_entry_uncompressed_bytes {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "ZIP entry declared size exceeds limit",
        ));
    }
    if declared_size > 0
        && (compressed_size == 0
            || declared_size > compressed_size.saturating_mul(limits.max_inflation_ratio))
    {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "ZIP entry declared inflation ratio exceeds limit",
        ));
    }

    let prealloc = declared_size.min(1024 * 1024) as usize;
    let mut out = Vec::with_capacity(prealloc);
    let mut limited = entry.take(limits.max_entry_uncompressed_bytes.saturating_add(1));
    let mut buf = [0u8; 16 * 1024];

    loop {
        check_wall_clock(started_at, limits)?;
        let n = limited
            .read(&mut buf)
            .map_err(|_| AppError::new(ErrorCode::ParseFailed, "Failed to decompress ZIP entry"))?;
        if n == 0 {
            break;
        }
        let next_len = out.len() as u64 + n as u64;
        if next_len > limits.max_entry_uncompressed_bytes {
            return Err(AppError::new(
                ErrorCode::ArchiveLimit,
                "ZIP entry actual uncompressed size exceeds limit",
            ));
        }
        if compressed_size == 0
            || next_len > compressed_size.saturating_mul(limits.max_inflation_ratio)
        {
            return Err(AppError::new(
                ErrorCode::ArchiveLimit,
                "ZIP entry actual inflation ratio exceeds limit",
            ));
        }
        out.extend_from_slice(&buf[..n]);
    }

    Ok(out)
}

/// Scans the ZIP Central Directory directly to reject duplicate entry names,
/// path traversal, and entry count overflows before `ZipArchive` deduplicates them.
pub fn scan_central_directory<R: Read + Seek>(
    reader: &mut R,
    archive_len: u64,
    limits: &ParserLimits,
) -> Result<(), AppError> {
    const EOCD_MIN_LEN: usize = 22;
    const MAX_COMMENT_SEARCH: usize = 65_535 + EOCD_MIN_LEN;

    let tail_len = (archive_len as usize).min(MAX_COMMENT_SEARCH);
    if tail_len < EOCD_MIN_LEN {
        return Err(AppError::new(
            ErrorCode::UnsupportedFormat,
            "Invalid or truncated ZIP archive",
        ));
    }

    reader.seek(SeekFrom::Start(archive_len - tail_len as u64))?;
    let mut tail = vec![0u8; tail_len];
    reader.read_exact(&mut tail)?;

    let eocd_pos = (0..=tail.len() - EOCD_MIN_LEN)
        .rev()
        .find(|&i| {
            tail[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] && {
                let comment_len = u16::from_le_bytes([tail[i + 20], tail[i + 21]]) as usize;
                i + EOCD_MIN_LEN + comment_len == tail.len()
            }
        })
        .ok_or_else(|| AppError::new(ErrorCode::UnsupportedFormat, "ZIP EOCD record not found"))?;

    let eocd = &tail[eocd_pos..];
    let mut total_entries = u16::from_le_bytes([eocd[10], eocd[11]]) as u64;
    let mut cd_size = u32::from_le_bytes([eocd[12], eocd[13], eocd[14], eocd[15]]) as u64;
    let mut cd_offset = u32::from_le_bytes([eocd[16], eocd[17], eocd[18], eocd[19]]) as u64;

    if total_entries == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        let eocd_abs = archive_len - tail_len as u64 + eocd_pos as u64;
        if eocd_abs >= 20 {
            reader.seek(SeekFrom::Start(eocd_abs - 20))?;
            let mut loc = [0u8; 20];
            reader.read_exact(&mut loc)?;
            if loc[0..4] == [0x50, 0x4b, 0x06, 0x07] {
                let z64_off = u64::from_le_bytes(loc[8..16].try_into().unwrap());
                if z64_off + 56 <= archive_len {
                    reader.seek(SeekFrom::Start(z64_off))?;
                    let mut z64 = [0u8; 56];
                    reader.read_exact(&mut z64)?;
                    if z64[0..4] == [0x50, 0x4b, 0x06, 0x06] {
                        total_entries = u64::from_le_bytes(z64[32..40].try_into().unwrap());
                        cd_size = u64::from_le_bytes(z64[40..48].try_into().unwrap());
                        cd_offset = u64::from_le_bytes(z64[48..56].try_into().unwrap());
                    }
                }
            }
        }
    }

    if total_entries > limits.max_zip_entries as u64 {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "ZIP entry count exceeds limit",
        ));
    }
    if cd_offset.saturating_add(cd_size) > archive_len || cd_size > 64 * 1024 * 1024 {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "Invalid ZIP central directory bounds",
        ));
    }

    reader.seek(SeekFrom::Start(cd_offset))?;
    let mut cd_buf = vec![0u8; cd_size as usize];
    reader.read_exact(&mut cd_buf)?;

    let mut seen = HashSet::with_capacity(total_entries as usize);
    let mut pos = 0usize;
    while pos + 46 <= cd_buf.len() {
        if cd_buf[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err(AppError::new(
                ErrorCode::ParseFailed,
                "Invalid ZIP central directory header",
            ));
        }
        let name_len = u16::from_le_bytes([cd_buf[pos + 28], cd_buf[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([cd_buf[pos + 30], cd_buf[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([cd_buf[pos + 32], cd_buf[pos + 33]]) as usize;
        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_buf.len() {
            return Err(AppError::new(
                ErrorCode::ParseFailed,
                "Truncated ZIP central directory entry",
            ));
        }
        let name = std::str::from_utf8(&cd_buf[name_start..name_end])
            .map_err(|_| AppError::new(ErrorCode::ParseFailed, "Non-UTF-8 ZIP entry name"))?;
        validate_entry_name(name)?;
        if !seen.insert(name) {
            return Err(AppError::new(
                ErrorCode::ParseFailed,
                "Duplicate ZIP entry detected",
            ));
        }
        pos = next_pos;
    }

    reader.seek(SeekFrom::Start(0))?;
    Ok(())
}
