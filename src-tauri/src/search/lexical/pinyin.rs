use std::collections::HashMap;
use std::sync::OnceLock;

use pinyin::ToPinyin;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Default)]
pub struct PinyinTitle {
    pub full: String,
    pub initials: String,
    pub full_char_utf16_spans: Vec<(u32, u32)>,
    pub init_char_utf16_spans: Vec<(u32, u32)>,
}

/// Phrase-first polyphone overrides for deterministic pinyin generation.
/// Checked longest-first (4, 3, 2 chars) before falling back to single-char `pinyin`.
const PHRASE_OVERRIDES: &[(&str, &[&str])] = &[
    // 4-char
    ("差不多", &["cha", "bu", "duo"]),
    ("行不行", &["xing", "bu", "xing"]),
    // 3-char
    ("为什么", &["wei", "shen", "me"]),
    // 2-char
    ("重庆", &["chong", "qing"]),
    ("重复", &["chong", "fu"]),
    ("重新", &["chong", "xin"]),
    ("重做", &["chong", "zuo"]),
    ("重来", &["chong", "lai"]),
    ("重塑", &["chong", "su"]),
    ("重叠", &["chong", "die"]),
    ("重现", &["chong", "xian"]),
    ("重启", &["chong", "qi"]),
    ("重要", &["zhong", "yao"]),
    ("重点", &["zhong", "dian"]),
    ("重量", &["zhong", "liang"]),
    ("严重", &["yan", "zhong"]),
    ("稳重", &["wen", "zhong"]),
    ("尊重", &["zun", "zhong"]),
    ("注重", &["zhu", "zhong"]),
    ("比重", &["bi", "zhong"]),
    ("权重", &["quan", "zhong"]),
    ("银行", &["yin", "hang"]),
    ("行业", &["hang", "ye"]),
    ("同行", &["tong", "hang"]),
    ("排行", &["pai", "hang"]),
    ("换行", &["huan", "hang"]),
    ("一行", &["yi", "hang"]),
    ("执行", &["zhi", "xing"]),
    ("运行", &["yun", "xing"]),
    ("进行", &["jin", "xing"]),
    ("可行", &["ke", "xing"]),
    ("行为", &["xing", "wei"]),
    ("行动", &["xing", "dong"]),
    ("行政", &["xing", "zheng"]),
    ("音乐", &["yin", "yue"]),
    ("乐器", &["yue", "qi"]),
    ("乐谱", &["yue", "pu"]),
    ("乐团", &["yue", "tuan"]),
    ("声乐", &["sheng", "yue"]),
    ("快乐", &["kuai", "le"]),
    ("乐观", &["le", "guan"]),
    ("乐趣", &["le", "qu"]),
    ("娱乐", &["yu", "le"]),
    ("成长", &["cheng", "zhang"]),
    ("增长", &["zeng", "zhang"]),
    ("长短", &["chang", "duan"]),
    ("长度", &["chang", "du"]),
    ("长期", &["chang", "qi"]),
    ("长久", &["chang", "jiu"]),
    ("长远", &["chang", "yuan"]),
    ("擅长", &["shan", "chang"]),
    ("调度", &["diao", "du"]),
    ("调动", &["diao", "dong"]),
    ("回调", &["hui", "diao"]),
    ("调查", &["diao", "cha"]),
    ("协调", &["xie", "tiao"]),
    ("微调", &["wei", "tiao"]),
    ("调优", &["tiao", "you"]),
    ("调整", &["tiao", "zheng"]),
    ("调试", &["tiao", "shi"]),
    ("调节", &["tiao", "jie"]),
    ("空调", &["kong", "tiao"]),
    ("处理", &["chu", "li"]),
    ("处置", &["chu", "zhi"]),
    ("处分", &["chu", "fen"]),
    ("处罚", &["chu", "fa"]),
    ("处于", &["chu", "yu"]),
    ("到处", &["dao", "chu"]),
    ("好处", &["hao", "chu"]),
    ("用处", &["yong", "chu"]),
    ("长处", &["chang", "chu"]),
    ("出处", &["chu", "chu"]),
    ("计划", &["ji", "hua"]),
    ("规划", &["gui", "hua"]),
    ("划分", &["hua", "fen"]),
    ("划线", &["hua", "xian"]),
    ("划归", &["hua", "gui"]),
    ("划算", &["hua", "suan"]),
    ("角色", &["jue", "se"]),
    ("主角", &["zhu", "jue"]),
    ("配角", &["pei", "jue"]),
    ("视角", &["shi", "jiao"]),
    ("会计", &["kuai", "ji"]),
    ("机会", &["ji", "hui"]),
    ("会议", &["hui", "yi"]),
    ("协会", &["xie", "hui"]),
    ("体会", &["ti", "hui"]),
    ("差异", &["cha", "yi"]),
    ("差别", &["cha", "bie"]),
    ("差错", &["cha", "cuo"]),
    ("偏差", &["pian", "cha"]),
    ("误差", &["wu", "cha"]),
    ("朝向", &["chao", "xiang"]),
    ("朝代", &["chao", "dai"]),
    ("朝阳", &["zhao", "yang"]),
    ("数据", &["shu", "ju"]),
    ("数量", &["shu", "liang"]),
    ("数字", &["shu", "zi"]),
    ("数学", &["shu", "xue"]),
    ("参数", &["can", "shu"]),
    ("函数", &["han", "shu"]),
    ("计数", &["ji", "shu"]),
    ("总数", &["zong", "shu"]),
    ("分数", &["fen", "shu"]),
    ("系数", &["xi", "shu"]),
    ("降低", &["jiang", "di"]),
    ("降级", &["jiang", "ji"]),
    ("下降", &["xia", "jiang"]),
    ("降落", &["jiang", "luo"]),
    ("传输", &["chuan", "shu"]),
    ("传递", &["chuan", "di"]),
    ("上传", &["shang", "chuan"]),
    ("下载", &["xia", "zai"]),
    ("记载", &["ji", "zai"]),
    ("负载", &["fu", "zai"]),
    ("承载", &["cheng", "zai"]),
    ("缓存", &["huan", "cun"]),
    ("存储", &["cun", "chu"]),
    ("提供", &["ti", "gong"]),
    ("供应", &["gong", "ying"]),
    ("了解", &["liao", "jie"]),
    ("解决", &["jie", "jue"]),
    ("解析", &["jie", "xi"]),
    ("解释", &["jie", "shi"]),
];

struct OverrideEntry {
    tail: Vec<char>,
    syllables: &'static [&'static str],
}

fn override_index() -> &'static HashMap<char, Vec<OverrideEntry>> {
    static INDEX: OnceLock<HashMap<char, Vec<OverrideEntry>>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut map: HashMap<char, Vec<OverrideEntry>> = HashMap::new();
        for &(phrase, syllables) in PHRASE_OVERRIDES {
            let mut chars = phrase.chars();
            if let Some(first) = chars.next() {
                map.entry(first).or_default().push(OverrideEntry {
                    tail: chars.collect(),
                    syllables,
                });
            }
        }
        // Longest phrase first within each first-char bucket.
        for entries in map.values_mut() {
            entries.sort_by_key(|a| std::cmp::Reverse(a.tail.len()));
        }
        map
    })
}

#[inline]
fn match_phrase_override(chars: &[char], idx: usize) -> Option<(usize, &'static [&'static str])> {
    let entries = override_index().get(&chars[idx])?;
    let rem = &chars[idx + 1..];
    for entry in entries {
        let tail_len = entry.tail.len();
        if rem.len() >= tail_len && rem[..tail_len] == entry.tail[..] {
            return Some((tail_len + 1, entry.syllables));
        }
    }
    None
}

#[inline]
fn push_syllable(syl: &str, span: (u32, u32), record_spans: bool, out: &mut PinyinTitle) {
    let mut first_char = None;
    for ch in syl.chars() {
        let norm = match ch {
            'ü' | 'Ü' => 'v',
            c => c.to_ascii_lowercase(),
        };
        if norm.is_ascii_alphanumeric() {
            if first_char.is_none() {
                first_char = Some(norm);
            }
            out.full.push(norm);
            if record_spans {
                out.full_char_utf16_spans.push(span);
            }
        }
    }
    if let Some(first) = first_char {
        out.initials.push(first);
        if record_spans {
            out.init_char_utf16_spans.push(span);
        }
    }
}

fn title_to_pinyin_inner(raw_title: &str, record_spans: bool) -> PinyinTitle {
    let mut out = PinyinTitle::default();
    if raw_title.is_empty() {
        return out;
    }

    // Fast path for pure ASCII titles (zero NFKC, zero pinyin table lookup).
    if raw_title.is_ascii() {
        out.full.reserve(raw_title.len());
        out.initials.reserve(raw_title.len() / 2 + 1);
        if record_spans {
            out.full_char_utf16_spans.reserve(raw_title.len());
            out.init_char_utf16_spans.reserve(raw_title.len() / 2 + 1);
        }
        let mut in_ascii_word = false;
        for (idx, b) in raw_title.bytes().enumerate() {
            if b.is_ascii_alphanumeric() {
                let lower = b.to_ascii_lowercase() as char;
                let span = (idx as u32, (idx + 1) as u32);
                out.full.push(lower);
                if record_spans {
                    out.full_char_utf16_spans.push(span);
                }
                if !in_ascii_word {
                    out.initials.push(lower);
                    if record_spans {
                        out.init_char_utf16_spans.push(span);
                    }
                    in_ascii_word = true;
                }
            } else {
                in_ascii_word = false;
            }
        }
        return out;
    }

    let char_est = raw_title.len();
    out.full.reserve(char_est);
    out.initials.reserve(char_est / 2 + 1);
    if record_spans {
        out.full_char_utf16_spans.reserve(char_est);
        out.init_char_utf16_spans.reserve(char_est / 2 + 1);
    }

    // NFKC-normalize each source char while preserving its UTF-16 span in `raw_title`.
    let mut norm_chars: Vec<char> = Vec::with_capacity(char_est);
    let mut norm_spans: Vec<(u32, u32)> = if record_spans {
        Vec::with_capacity(char_est)
    } else {
        Vec::new()
    };
    let mut utf16_pos = 0u32;
    let mut buf = [0u8; 4];

    for ch in raw_title.chars() {
        let next_utf16 = utf16_pos + ch.len_utf16() as u32;
        if ch.is_ascii() {
            norm_chars.push(ch);
            if record_spans {
                norm_spans.push((utf16_pos, next_utf16));
            }
        } else {
            let single = ch.encode_utf8(&mut buf);
            for nc in single.nfkc() {
                norm_chars.push(nc);
                if record_spans {
                    norm_spans.push((utf16_pos, next_utf16));
                }
            }
        }
        utf16_pos = next_utf16;
    }

    let mut i = 0usize;
    let mut in_ascii_word = false;

    while i < norm_chars.len() {
        let ch = norm_chars[i];
        if !ch.is_ascii() {
            if let Some((phrase_len, syllables)) = match_phrase_override(&norm_chars, i) {
                in_ascii_word = false;
                for (offset, syl) in syllables.iter().enumerate() {
                    let span = if record_spans {
                        norm_spans[i + offset]
                    } else {
                        (0, 0)
                    };
                    push_syllable(syl, span, record_spans, &mut out);
                }
                i += phrase_len;
                continue;
            }
            if let Some(py) = ch.to_pinyin() {
                in_ascii_word = false;
                let span = if record_spans { norm_spans[i] } else { (0, 0) };
                push_syllable(py.plain(), span, record_spans, &mut out);
                i += 1;
                continue;
            }
        }

        if ch.is_ascii_alphanumeric() {
            let lower = ch.to_ascii_lowercase();
            let span = if record_spans { norm_spans[i] } else { (0, 0) };
            out.full.push(lower);
            if record_spans {
                out.full_char_utf16_spans.push(span);
            }
            if !in_ascii_word {
                out.initials.push(lower);
                if record_spans {
                    out.init_char_utf16_spans.push(span);
                }
                in_ascii_word = true;
            }
        } else {
            in_ascii_word = false;
        }

        i += 1;
    }

    out
}

/// Converts a topic title into toneless concatenated full pinyin and initials (`ü -> v`).
pub fn title_to_pinyin(raw_title: &str) -> PinyinTitle {
    title_to_pinyin_inner(raw_title, true)
}

/// Faster variant for indexing when UTF-16 highlight spans are not needed.
pub fn title_to_pinyin_strings(raw_title: &str) -> (String, String) {
    let py = title_to_pinyin_inner(raw_title, false);
    (py.full, py.initials)
}

/// Maps a pinyin match (either on `full` or `initials`) back to original title UTF-16 intervals.
pub fn find_pinyin_utf16_ranges(
    pinyin_str: &str,
    char_spans: &[(u32, u32)],
    needle_ascii: &str,
) -> Vec<[u32; 2]> {
    if needle_ascii.is_empty() || pinyin_str.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for (start_byte, matched) in pinyin_str.match_indices(needle_ascii) {
        let end_byte = start_byte + matched.len();
        if end_byte <= char_spans.len() && start_byte < end_byte {
            let start_u16 = char_spans[start_byte].0;
            let end_u16 = char_spans[end_byte - 1].1;
            ranges.push([start_u16, end_u16]);
        }
    }
    ranges
}
