use std::time::Instant;

use serde::Deserialize;

use crate::dto::TopicKind;
use crate::error::{AppError, ErrorCode};
use crate::parser::limits::{check_wall_clock, ParserLimits};
use crate::parser::{ParsedFormat, ParsedSheet, ParsedTopic};

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TextField {
    Str(String),
    Obj {
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        text: Option<String>,
    },
}

impl TextField {
    fn into_string(self) -> String {
        match self {
            Self::Str(s) => s,
            Self::Obj { content, text } => content.or(text).unwrap_or_default(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonPlainNote {
    content: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonHtmlNote {
    content: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonDeltaOp {
    insert: Option<TextField>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonOpsNote {
    ops: Vec<JsonDeltaOp>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonNotes {
    plain: Option<JsonPlainNote>,
    #[serde(rename = "realHTML")]
    real_html: Option<JsonHtmlNote>,
    html: Option<JsonHtmlNote>,
    ops: Option<JsonOpsNote>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonChildren {
    attached: Vec<JsonTopic>,
    detached: Vec<JsonTopic>,
    callout: Vec<JsonTopic>,
    summary: Vec<JsonTopic>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct JsonTopic {
    id: Option<String>,
    title: Option<TextField>,
    notes: Option<JsonNotes>,
    labels: Vec<TextField>,
    children: Option<JsonChildren>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct JsonSheet {
    id: Option<String>,
    title: Option<TextField>,
    root_topic: Option<JsonTopic>,
}

pub fn parse_content_json(
    bytes: &[u8],
    limits: &ParserLimits,
    started_at: Instant,
) -> Result<(ParsedFormat, Vec<ParsedSheet>), AppError> {
    if bytes.is_empty() {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "content.json is empty",
        ));
    }

    let sheets: Vec<JsonSheet> = serde_json::from_slice(bytes).map_err(|_| {
        AppError::new(
            ErrorCode::ParseFailed,
            "Invalid or unsupported content.json",
        )
    })?;

    if sheets.is_empty() {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "content.json contains no sheets",
        ));
    }

    let mut topic_budget = limits.max_topics_per_file;
    let mut parsed_sheets = Vec::with_capacity(sheets.len());

    for (idx, sheet) in sheets.into_iter().enumerate() {
        check_wall_clock(started_at, limits)?;
        let Some(root_raw) = sheet.root_topic else {
            return Err(AppError::new(
                ErrorCode::ParseFailed,
                "Sheet missing rootTopic in content.json",
            ));
        };
        let root = convert_topic(
            root_raw,
            TopicKind::Root,
            0,
            limits,
            started_at,
            &mut topic_budget,
        )?;
        parsed_sheets.push(ParsedSheet {
            id: sheet.id.unwrap_or_default(),
            title: sheet
                .title
                .map(TextField::into_string)
                .unwrap_or_else(|| format!("Sheet {}", idx + 1)),
            ordinal: idx,
            root,
        });
    }

    Ok((ParsedFormat::Json, parsed_sheets))
}

fn convert_topic(
    raw: JsonTopic,
    kind: TopicKind,
    depth: usize,
    limits: &ParserLimits,
    started_at: Instant,
    remaining_topics: &mut usize,
) -> Result<ParsedTopic, AppError> {
    if (*remaining_topics & 0xFF) == 0 {
        check_wall_clock(started_at, limits)?;
    }
    if *remaining_topics == 0 {
        return Err(AppError::new(
            ErrorCode::ArchiveLimit,
            "Topic count exceeds per-file limit",
        ));
    }
    *remaining_topics -= 1;

    let title = raw.title.map(TextField::into_string).unwrap_or_default();
    let notes_plain = extract_notes(raw.notes);
    let labels = raw.labels.into_iter().map(TextField::into_string).collect();

    let mut children = Vec::new();
    if depth < limits.max_topic_depth {
        if let Some(ch) = raw.children {
            for child in ch.attached {
                children.push(convert_topic(
                    child,
                    TopicKind::Attached,
                    depth + 1,
                    limits,
                    started_at,
                    remaining_topics,
                )?);
            }
            for child in ch.callout {
                children.push(convert_topic(
                    child,
                    TopicKind::Attached,
                    depth + 1,
                    limits,
                    started_at,
                    remaining_topics,
                )?);
            }
            for child in ch.summary {
                children.push(convert_topic(
                    child,
                    TopicKind::Attached,
                    depth + 1,
                    limits,
                    started_at,
                    remaining_topics,
                )?);
            }
            for child in ch.detached {
                children.push(convert_topic(
                    child,
                    TopicKind::Detached,
                    depth + 1,
                    limits,
                    started_at,
                    remaining_topics,
                )?);
            }
        }
    }

    Ok(ParsedTopic {
        id: raw.id.unwrap_or_default(),
        kind,
        title,
        notes_plain,
        labels,
        children,
    })
}

fn extract_notes(notes: Option<JsonNotes>) -> String {
    let Some(n) = notes else {
        return String::new();
    };
    if let Some(plain) = n.plain.and_then(|p| p.content) {
        if !plain.is_empty() {
            return plain;
        }
    }
    if let Some(html) = n
        .real_html
        .and_then(|h| h.content)
        .or_else(|| n.html.and_then(|h| h.content))
    {
        let stripped = strip_html_preserving_paragraphs(&html);
        if !stripped.is_empty() {
            return stripped;
        }
    }
    if let Some(ops) = n.ops {
        let mut buf = String::new();
        for op in ops.ops {
            if let Some(ins) = op.insert {
                buf.push_str(&ins.into_string());
            }
        }
        return buf.trim().to_string();
    }
    String::new()
}

pub(crate) fn strip_html_preserving_paragraphs(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            for t in chars.by_ref() {
                if t == '>' {
                    break;
                }
                tag.push(t);
            }
            let tag_lower = tag.trim().to_ascii_lowercase();
            let is_break = tag_lower == "br"
                || tag_lower == "br/"
                || tag_lower == "br /"
                || tag_lower.starts_with("/p")
                || tag_lower.starts_with("/div")
                || tag_lower.starts_with("/li")
                || tag_lower.starts_with("/h");
            if is_break && !out.ends_with('\n') && !out.is_empty() {
                out.push('\n');
            }
        } else {
            out.push(ch);
        }
    }

    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");

    decoded.trim().to_string()
}
