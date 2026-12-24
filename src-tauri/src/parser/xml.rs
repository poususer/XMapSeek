use std::time::Instant;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

use crate::dto::TopicKind;
use crate::error::{AppError, ErrorCode};
use crate::parser::limits::{check_wall_clock, ParserLimits};
use crate::parser::{ParsedFormat, ParsedSheet, ParsedTopic};

#[derive(Debug)]
struct XmlSheetBuilder {
    id: String,
    title: String,
    ordinal: usize,
    root: Option<ParsedTopic>,
}

#[derive(Debug)]
struct XmlTopicBuilder {
    id: String,
    kind: TopicKind,
    title: String,
    notes_plain_text: String,
    notes_html_text: String,
    labels: Vec<String>,
    children: Vec<ParsedTopic>,
    depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextTarget {
    None,
    SheetTitle,
    TopicTitle,
    NotesPlain,
    NotesHtml,
    Label,
}

pub fn parse_content_xml(
    bytes: &[u8],
    limits: &ParserLimits,
    started_at: Instant,
) -> Result<(ParsedFormat, Vec<ParsedSheet>), AppError> {
    if bytes.is_empty() {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "content.xml is empty",
        ));
    }

    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(false);

    let mut sheets: Vec<ParsedSheet> = Vec::new();
    let mut current_sheet: Option<XmlSheetBuilder> = None;
    let mut topic_stack: Vec<XmlTopicBuilder> = Vec::new();
    let mut topics_type_stack: Vec<TopicKind> = Vec::new();
    let mut in_notes = false;
    let mut in_plain = false;
    let mut in_html = false;
    let mut in_labels = false;
    let mut in_label = false;
    let mut in_title = false;
    let mut saw_xmap_content = false;
    let mut remaining_topics = limits.max_topics_per_file;
    let mut event_tick = 0usize;

    loop {
        if (event_tick & 0xFF) == 0 {
            check_wall_clock(started_at, limits)?;
        }
        event_tick = event_tick.wrapping_add(1);
        match reader.read_event() {
            Ok(Event::DocType(_)) => {
                return Err(AppError::new(
                    ErrorCode::ParseFailed,
                    "DOCTYPE declarations are forbidden in content.xml",
                ));
            }
            Ok(Event::Start(e)) => {
                let name_bytes = e.local_name();
                let name = std::str::from_utf8(name_bytes.as_ref()).unwrap_or("");
                match name {
                    "xmap-content" => {
                        saw_xmap_content = true;
                    }
                    "sheet" => {
                        let id = attr_value(&e, "id").unwrap_or_default();
                        current_sheet = Some(XmlSheetBuilder {
                            id,
                            title: String::new(),
                            ordinal: sheets.len(),
                            root: None,
                        });
                    }
                    "topic" => {
                        if remaining_topics == 0 {
                            return Err(AppError::new(
                                ErrorCode::ArchiveLimit,
                                "Topic count exceeds per-file limit",
                            ));
                        }
                        remaining_topics -= 1;
                        let depth = topic_stack.len();
                        let kind = if depth == 0 {
                            TopicKind::Root
                        } else {
                            topics_type_stack
                                .last()
                                .copied()
                                .unwrap_or(TopicKind::Attached)
                        };
                        let id = attr_value(&e, "id").unwrap_or_default();
                        topic_stack.push(XmlTopicBuilder {
                            id,
                            kind,
                            title: String::new(),
                            notes_plain_text: String::new(),
                            notes_html_text: String::new(),
                            labels: Vec::new(),
                            children: Vec::new(),
                            depth,
                        });
                    }
                    "topics" => {
                        let kind = match attr_value(&e, "type").as_deref() {
                            Some("detached") => TopicKind::Detached,
                            _ => TopicKind::Attached,
                        };
                        topics_type_stack.push(kind);
                    }
                    "title" => {
                        in_title = true;
                    }
                    "notes" => {
                        in_notes = true;
                    }
                    "plain" if in_notes => {
                        in_plain = true;
                    }
                    "html" if in_notes => {
                        in_html = true;
                    }
                    "labels" => {
                        in_labels = true;
                    }
                    "label" if in_labels => {
                        in_label = true;
                        if let Some(top) = topic_stack.last_mut() {
                            top.labels.push(String::new());
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name_bytes = e.local_name();
                let name = std::str::from_utf8(name_bytes.as_ref()).unwrap_or("");
                if in_html && matches!(name, "br" | "p" | "div" | "li") {
                    if let Some(top) = topic_stack.last_mut() {
                        if !top.notes_html_text.is_empty() && !top.notes_html_text.ends_with('\n') {
                            top.notes_html_text.push('\n');
                        }
                    }
                } else if name == "topic" {
                    if remaining_topics == 0 {
                        return Err(AppError::new(
                            ErrorCode::ArchiveLimit,
                            "Topic count exceeds per-file limit",
                        ));
                    }
                    remaining_topics -= 1;
                    let depth = topic_stack.len();
                    let kind = if depth == 0 {
                        TopicKind::Root
                    } else {
                        topics_type_stack
                            .last()
                            .copied()
                            .unwrap_or(TopicKind::Attached)
                    };
                    let topic = ParsedTopic {
                        id: attr_value(&e, "id").unwrap_or_default(),
                        kind,
                        title: String::new(),
                        notes_plain: String::new(),
                        labels: Vec::new(),
                        children: Vec::new(),
                    };
                    attach_completed_topic(
                        topic,
                        depth,
                        limits,
                        &mut topic_stack,
                        &mut current_sheet,
                    );
                }
            }
            Ok(Event::Text(e)) => {
                let text = e.unescape().map_err(|_| {
                    AppError::new(
                        ErrorCode::ParseFailed,
                        "Invalid UTF-8 or forbidden entity in content.xml",
                    )
                })?;
                append_text(
                    current_target(in_title, in_plain, in_html, in_label, &topic_stack),
                    text.as_ref(),
                    &mut current_sheet,
                    &mut topic_stack,
                );
            }
            Ok(Event::CData(e)) => {
                let text = std::str::from_utf8(e.as_ref()).map_err(|_| {
                    AppError::new(ErrorCode::ParseFailed, "Invalid UTF-8 CDATA in content.xml")
                })?;
                append_text(
                    current_target(in_title, in_plain, in_html, in_label, &topic_stack),
                    text,
                    &mut current_sheet,
                    &mut topic_stack,
                );
            }
            Ok(Event::End(e)) => {
                let name_bytes = e.local_name();
                let name = std::str::from_utf8(name_bytes.as_ref()).unwrap_or("");
                match name {
                    "title" => {
                        in_title = false;
                    }
                    "plain" if in_notes => {
                        in_plain = false;
                    }
                    "html" if in_notes => {
                        in_html = false;
                    }
                    "notes" => {
                        in_notes = false;
                        in_plain = false;
                        in_html = false;
                    }
                    "label" if in_labels => {
                        in_label = false;
                    }
                    "labels" => {
                        in_labels = false;
                        in_label = false;
                    }
                    "p" | "div" | "li" if in_html => {
                        if let Some(top) = topic_stack.last_mut() {
                            if !top.notes_html_text.is_empty()
                                && !top.notes_html_text.ends_with('\n')
                            {
                                top.notes_html_text.push('\n');
                            }
                        }
                    }
                    "topics" => {
                        topics_type_stack.pop();
                    }
                    "topic" => {
                        if let Some(builder) = topic_stack.pop() {
                            let notes_plain = if !builder.notes_plain_text.trim().is_empty() {
                                builder.notes_plain_text.trim().to_string()
                            } else {
                                builder.notes_html_text.trim().to_string()
                            };
                            let topic = ParsedTopic {
                                id: builder.id,
                                kind: builder.kind,
                                title: builder.title,
                                notes_plain,
                                labels: builder.labels,
                                children: builder.children,
                            };
                            attach_completed_topic(
                                topic,
                                builder.depth,
                                limits,
                                &mut topic_stack,
                                &mut current_sheet,
                            );
                        }
                    }
                    "sheet" => {
                        if let Some(sb) = current_sheet.take() {
                            let Some(root) = sb.root else {
                                return Err(AppError::new(
                                    ErrorCode::ParseFailed,
                                    "Sheet missing root topic in content.xml",
                                ));
                            };
                            let title = if sb.title.is_empty() {
                                format!("Sheet {}", sb.ordinal + 1)
                            } else {
                                sb.title
                            };
                            sheets.push(ParsedSheet {
                                id: sb.id,
                                title,
                                ordinal: sb.ordinal,
                                root,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                return Err(AppError::new(
                    ErrorCode::ParseFailed,
                    "Malformed XML in content.xml",
                ));
            }
            _ => {}
        }
    }

    if !saw_xmap_content || sheets.is_empty() {
        return Err(AppError::new(
            ErrorCode::ParseFailed,
            "content.xml missing xmap-content or sheets",
        ));
    }

    Ok((ParsedFormat::Xml, sheets))
}

fn attach_completed_topic(
    topic: ParsedTopic,
    depth: usize,
    limits: &ParserLimits,
    topic_stack: &mut [XmlTopicBuilder],
    current_sheet: &mut Option<XmlSheetBuilder>,
) {
    if depth > limits.max_topic_depth {
        return;
    }
    if let Some(parent) = topic_stack.last_mut() {
        parent.children.push(topic);
    } else if let Some(sheet) = current_sheet.as_mut() {
        if sheet.root.is_none() {
            sheet.root = Some(topic);
        }
    }
}

fn current_target(
    in_title: bool,
    in_plain: bool,
    in_html: bool,
    in_label: bool,
    topic_stack: &[XmlTopicBuilder],
) -> TextTarget {
    if topic_stack.is_empty() {
        if in_title {
            TextTarget::SheetTitle
        } else {
            TextTarget::None
        }
    } else if in_title {
        TextTarget::TopicTitle
    } else if in_plain {
        TextTarget::NotesPlain
    } else if in_html {
        TextTarget::NotesHtml
    } else if in_label {
        TextTarget::Label
    } else {
        TextTarget::None
    }
}

fn append_text(
    target: TextTarget,
    text: &str,
    current_sheet: &mut Option<XmlSheetBuilder>,
    topic_stack: &mut [XmlTopicBuilder],
) {
    match target {
        TextTarget::None => {}
        TextTarget::SheetTitle => {
            if let Some(sheet) = current_sheet.as_mut() {
                sheet.title.push_str(text);
            }
        }
        TextTarget::TopicTitle => {
            if let Some(topic) = topic_stack.last_mut() {
                topic.title.push_str(text);
            }
        }
        TextTarget::NotesPlain => {
            if let Some(topic) = topic_stack.last_mut() {
                topic.notes_plain_text.push_str(text);
            }
        }
        TextTarget::NotesHtml => {
            if let Some(topic) = topic_stack.last_mut() {
                topic.notes_html_text.push_str(text);
            }
        }
        TextTarget::Label => {
            if let Some(topic) = topic_stack.last_mut() {
                if let Some(last_label) = topic.labels.last_mut() {
                    last_label.push_str(text);
                }
            }
        }
    }
}

fn attr_value(e: &BytesStart<'_>, key: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == key.as_bytes() {
            return attr.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}
