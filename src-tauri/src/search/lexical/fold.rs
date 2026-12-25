use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone)]
pub struct FoldedText {
    pub folded: String,
    pub char_utf16_spans: Vec<(u32, u32)>,
}

/// Applies NFKC normalization followed by Unicode lowercase folding.
#[inline]
pub fn fold_text(raw: &str) -> String {
    if raw.is_ascii() {
        return raw.to_ascii_lowercase();
    }
    raw.nfkc().flat_map(char::to_lowercase).collect()
}

/// Folds `raw` with NFKC + lowercase while recording the original UTF-16 span for each folded char.
pub fn fold_with_utf16_spans(raw: &str) -> FoldedText {
    if raw.is_ascii() {
        let mut folded = String::with_capacity(raw.len());
        let mut char_utf16_spans = Vec::with_capacity(raw.len());
        for (i, b) in raw.bytes().enumerate() {
            folded.push(b.to_ascii_lowercase() as char);
            let pos = i as u32;
            char_utf16_spans.push((pos, pos + 1));
        }
        return FoldedText {
            folded,
            char_utf16_spans,
        };
    }

    let mut folded = String::with_capacity(raw.len());
    let mut char_utf16_spans = Vec::with_capacity(raw.len());
    let mut utf16_pos = 0u32;
    let mut buf = [0u8; 4];

    for ch in raw.chars() {
        let next_utf16 = utf16_pos + ch.len_utf16() as u32;
        if ch.is_ascii() {
            folded.push(ch.to_ascii_lowercase());
            char_utf16_spans.push((utf16_pos, next_utf16));
        } else {
            let single = ch.encode_utf8(&mut buf);
            for fc in single.nfkc().flat_map(char::to_lowercase) {
                folded.push(fc);
                char_utf16_spans.push((utf16_pos, next_utf16));
            }
        }
        utf16_pos = next_utf16;
    }

    FoldedText {
        folded,
        char_utf16_spans,
    }
}

/// Maps a non-overlapping substring search of `needle_folded` back to UTF-16 `[start, end]` intervals in `raw`.
pub fn find_utf16_ranges(raw: &str, needle_folded: &str) -> Vec<[u32; 2]> {
    if needle_folded.is_empty() || raw.is_empty() {
        return Vec::new();
    }
    if raw.is_ascii() && needle_folded.is_ascii() {
        let hay = raw.as_bytes();
        let needle = needle_folded.as_bytes();
        let nlen = needle.len();
        if nlen > hay.len() {
            return Vec::new();
        }
        let mut ranges = Vec::new();
        let mut i = 0usize;
        while i + nlen <= hay.len() {
            if hay[i..i + nlen]
                .iter()
                .zip(needle.iter())
                .all(|(&a, &b)| a.to_ascii_lowercase() == b)
            {
                ranges.push([i as u32, (i + nlen) as u32]);
                i += nlen;
            } else {
                i += 1;
            }
        }
        return ranges;
    }

    let folded = fold_with_utf16_spans(raw);
    if !folded.folded.contains(needle_folded) {
        return Vec::new();
    }

    let mut byte_to_char = vec![0usize; folded.folded.len() + 1];
    for (ci, (bi, ch)) in folded.folded.char_indices().enumerate() {
        byte_to_char[bi] = ci;
        byte_to_char[bi + ch.len_utf8()] = ci + 1;
    }

    let mut ranges = Vec::new();
    for (start_byte, matched) in folded.folded.match_indices(needle_folded) {
        let end_byte = start_byte + matched.len();
        let char_start = byte_to_char[start_byte];
        let char_end = byte_to_char[end_byte];
        if char_start < char_end && char_end <= folded.char_utf16_spans.len() {
            let start_u16 = folded.char_utf16_spans[char_start].0;
            let end_u16 = folded.char_utf16_spans[char_end - 1].1;
            ranges.push([start_u16, end_u16]);
        }
    }
    ranges
}

/// Returns the first character offset of `needle_folded` inside `haystack_folded`, if present.
#[inline]
pub fn first_char_offset(haystack_folded: &str, needle_folded: &str) -> Option<usize> {
    let byte_idx = haystack_folded.find(needle_folded)?;
    if haystack_folded.is_ascii() {
        Some(byte_idx)
    } else {
        Some(haystack_folded[..byte_idx].chars().count())
    }
}
