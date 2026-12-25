use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};

use tracing_subscriber::fmt::MakeWriter;

static TRACING_INIT: OnceLock<()> = OnceLock::new();

/// Scrubs credentials, absolute file paths, and sensitive key=value fields from log output (`W4-B06`).
pub fn redact_log_message(raw: &str) -> String {
    let s1 = scrub_bearer_tokens(raw);
    let s2 = scrub_sk_keys(&s1);
    let s3 = scrub_sensitive_kvs(&s2);
    scrub_paths(&s3)
}

fn scrub_bearer_tokens(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = find_ascii_ci(rest, "bearer ") {
        out.push_str(&rest[..pos]);
        out.push_str("Bearer [REDACTED]");
        let after = &rest[pos + "bearer ".len()..];
        let token_len = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
            .unwrap_or(after.len());
        rest = &after[token_len..];
    }
    out.push_str(rest);
    out
}

fn scrub_sk_keys(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find("sk-") {
        let after = &rest[pos + 3..];
        let tok_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
            .count();
        if tok_len >= 6 {
            out.push_str(&rest[..pos]);
            out.push_str("[REDACTED_KEY]");
            rest = &after[tok_len..];
        } else {
            out.push_str(&rest[..pos + 3]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn scrub_sensitive_kvs(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((pos, prefix_len)) = find_sensitive_kv(rest) {
        out.push_str(&rest[..pos + prefix_len]);
        out.push_str("[REDACTED]");
        let after = &rest[pos + prefix_len..];
        let val_len = skip_sensitive_value(after);
        rest = &after[val_len..];
    }
    out.push_str(rest);
    out
}

fn scrub_paths(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some((pos, path_len)) = find_path_span(rest) {
        out.push_str(&rest[..pos]);
        out.push_str("[PATH_REDACTED]");
        rest = &rest[pos + path_len..];
    }
    out.push_str(rest);
    out
}

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle_lower.as_bytes();
    if n_bytes.is_empty() || h_bytes.len() < n_bytes.len() {
        return None;
    }
    for i in 0..=h_bytes.len() - n_bytes.len() {
        if h_bytes[i..i + n_bytes.len()]
            .iter()
            .zip(n_bytes.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
        {
            return Some(i);
        }
    }
    None
}

fn find_sensitive_kv(s: &str) -> Option<(usize, usize)> {
    const KEYS: [&str; 10] = [
        "api_key=",
        "apikey=",
        "token=",
        "password=",
        "secret=",
        "query=",
        "title=",
        "notes=",
        "clipboard=",
        "raw_response=",
    ];
    let mut best: Option<(usize, usize)> = None;
    for key in KEYS {
        if let Some(pos) = find_ascii_ci(s, key) {
            let boundary_ok = pos == 0
                || !s.as_bytes()[pos - 1].is_ascii_alphanumeric() && s.as_bytes()[pos - 1] != b'_';
            if boundary_ok && best.is_none_or(|(bpos, _)| pos < bpos) {
                best = Some((pos, key.len()));
            }
        }
    }
    best
}

fn skip_sensitive_value(after: &str) -> usize {
    if let Some(first) = after.chars().next() {
        if first == '"' || first == '\'' {
            let mut escaped = false;
            for (idx, ch) in after[first.len_utf8()..].char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                if ch == first {
                    return first.len_utf8() + idx + ch.len_utf8();
                }
            }
            return after.len();
        }
    }
    after
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '}'))
        .unwrap_or(after.len())
}

fn find_path_span(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        if i + 2 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut end = i + 3;
            while end < bytes.len()
                && !bytes[end].is_ascii_whitespace()
                && !matches!(bytes[end], b'"' | b'\'' | b',' | b';' | b')')
            {
                end += 1;
            }
            return Some((i, end - i));
        }
        for prefix in ["/Users/", "/home/"] {
            if s[i..].starts_with(prefix)
                && (i == 0
                    || bytes[i - 1].is_ascii_whitespace()
                    || matches!(bytes[i - 1], b'"' | b'\'' | b'='))
            {
                let mut end = i + prefix.len();
                while end < bytes.len()
                    && !bytes[end].is_ascii_whitespace()
                    && !matches!(bytes[end], b'"' | b'\'' | b',' | b';' | b')')
                {
                    end += 1;
                }
                return Some((i, end - i));
            }
        }
    }
    None
}

pub struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            buf: Vec::new(),
        }
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        if let Some(last_nl) = self.buf.iter().rposition(|b| *b == b'\n') {
            let chunk: Vec<u8> = self.buf.drain(..=last_nl).collect();
            let text = String::from_utf8_lossy(&chunk);
            let scrubbed = redact_log_message(&text);
            self.inner.write_all(scrubbed.as_bytes())?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let chunk = std::mem::take(&mut self.buf);
            let text = String::from_utf8_lossy(&chunk);
            let scrubbed = redact_log_message(&text);
            self.inner.write_all(scrubbed.as_bytes())?;
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

#[derive(Clone, Default)]
pub struct SharedLogBuffer {
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl SharedLogBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contents(&self) -> String {
        self.bytes
            .lock()
            .map(|g| String::from_utf8_lossy(&g).to_string())
            .unwrap_or_default()
    }
}

pub struct SharedBufferHandle(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBufferHandle {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut g) = self.0.lock() {
            g.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedLogBuffer {
    type Writer = RedactingWriter<SharedBufferHandle>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(SharedBufferHandle(Arc::clone(&self.bytes)))
    }
}

struct RedactingStderrMakeWriter;

impl<'a> MakeWriter<'a> for RedactingStderrMakeWriter {
    type Writer = RedactingWriter<io::Stderr>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(io::stderr())
    }
}

pub fn init_redacted_tracing() {
    TRACING_INIT.get_or_init(|| {
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(RedactingStderrMakeWriter)
            .with_ansi(false)
            .try_init();
    });
}
