use crate::language::{extension_of, file_name_of};
use crate::pattern::Pattern;
use crate::rule::{Report, WholeFile};
use crate::text::{merge_sorted_ranges, ranges_contain_offset};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_DISTINCT_FONT_SIZES: usize = 4;
const TOKEN_PATH_WORDS: [&str; 4] = ["token", "theme", "brand", "design"];
const STYLESHEET_EXTENSIONS: [&str; 4] = ["css", "scss", "sass", "less"];

static CSS_FONT_SIZE: Pattern = Pattern::new(r#"(?i)(?<![\w-])font-size\s*:\s*([^;}"'\n]+)"#);
static JS_FONT_SIZE: Pattern = Pattern::new(r#"(?<![\w-])fontSize\s*:\s*(?:\d+(?:\.\d+)?|["'`][^"'`\n]+["'`])"#);
static CSS_FONT_SHORTHAND: Pattern = Pattern::new(r#"(?i)(?<![\w-])font\s*:\s*([^;}"'\n]+)"#);
static TAILWIND_FONT_SIZE: Pattern = Pattern::new(r"(?<![\w-])text-(?:xs|sm|base|lg|[2-9]?xl|\[\d+(?:\.\d+)?(?:px|rem|em)\])(?![\w-])");
static CSS_CUSTOM_FONT_TOKEN: Pattern = Pattern::new(r"(?i)--(?:type|font-size)-[a-z0-9-]+\s*:\s*\d+(?:\.\d+)?(?:px|rem|em)\b");
static CSS_COMMENT: Pattern = Pattern::new(r"/\*[\s\S]*?\*/");
static HTML_COMMENT: Pattern = Pattern::new(r"<!--[\s\S]*?-->");
static FENCED_CODE: Pattern = Pattern::new(r"(?ms)^```[^\n]*\n[\s\S]*?^```");

pub(crate) fn is_token_stylesheet_path(path: &str, text: &str) -> bool {
    let is_stylesheet = extension_of(path).is_some_and(|ext| STYLESHEET_EXTENSIONS.contains(&ext.as_str()));
    if !is_stylesheet {
        return false;
    }
    let lowered_name = file_name_of(path).to_ascii_lowercase();
    TOKEN_PATH_WORDS.iter().any(|word| lowered_name.contains(word)) || CSS_CUSTOM_FONT_TOKEN.matches(text)
}

fn is_token_stylesheet(file: &WholeFile) -> bool {
    is_token_stylesheet_path(file.path, file.text)
}

fn line_comment_start(line: &[u8]) -> Option<usize> {
    let mut quote: Option<u8> = None;
    let mut index = 0_usize;
    while index < line.len() {
        let byte = line[index];
        if let Some(open) = quote {
            let step = if byte == b'\\' && index + 1 < line.len() { 2 } else { 1 };
            if step == 1 && byte == open {
                quote = None;
            }
            index += step;
            continue;
        }
        if matches!(byte, b'"' | b'\'' | b'`') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte == b'/' && index + 1 < line.len() && line[index + 1] == b'/' && (index == 0 || line[index - 1] != b':') {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn line_comment_ranges(text: &str) -> Vec<Range<usize>> {
    if !text.contains("//") {
        return Vec::new();
    }
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut line_start = 0_usize;
    while line_start < bytes.len() {
        let line_end = bytes[line_start..].iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |offset| line_start + offset);
        if let Some(relative_start) = line_comment_start(&bytes[line_start..line_end]) {
            ranges.push(line_start + relative_start..line_end);
        }
        line_start = (line_end + 1).min(bytes.len());
    }
    ranges
}

fn mdx_line_inline_code_ranges(line: &str, line_start: usize, ranges: &mut Vec<Range<usize>>) {
    let bytes = line.as_bytes();
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut positions_by_ticks: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut brace_depth = 0_usize;
    let mut index = 0_usize;
    while index < bytes.len() {
        if bytes[index] == b'{' {
            brace_depth += 1;
            index += 1;
            continue;
        }
        if bytes[index] == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            index += 1;
            continue;
        }
        if bytes[index] != b'`' {
            index += 1;
            continue;
        }
        let start = index;
        let ticks = bytes[index..].iter().take_while(|byte| **byte == b'`').count();
        let run_index = runs.len();
        runs.push((start, ticks, brace_depth > 0));
        positions_by_ticks.entry(ticks).or_default().push(run_index);
        index += ticks;
    }
    let mut cursor = 0_usize;
    while cursor < runs.len() {
        let (open_start, ticks, is_in_jsx) = runs[cursor];
        let Some(matching) = positions_by_ticks.get(&ticks) else {
            cursor += 1;
            continue;
        };
        let next_pos = matching.partition_point(|&run_index| run_index <= cursor);
        let Some(&close_run) = matching.get(next_pos) else {
            cursor += 1;
            continue;
        };
        let (close_start, _, _) = runs[close_run];
        if !is_in_jsx && !line[open_start + ticks..close_start].contains("${") {
            ranges.push(line_start + open_start..line_start + close_start + ticks);
        }
        cursor = close_run + 1;
    }
}

fn mdx_inline_code_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut line_start = 0_usize;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        if line.contains('`') {
            mdx_line_inline_code_ranges(line, line_start, &mut ranges);
        }
        line_start += raw_line.len();
    }
    ranges
}

fn ignored_ranges(file: &WholeFile) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for (needle, pattern) in [("```", &FENCED_CODE), ("/*", &CSS_COMMENT), ("<!--", &HTML_COMMENT)] {
        if file.text.contains(needle) {
            ranges.extend(pattern.ranges_in(file.text));
        }
    }
    ranges.extend(line_comment_ranges(file.text));
    if extension_of(file.path).as_deref() == Some("mdx") && file.text.contains('`') {
        ranges.extend(mdx_inline_code_ranges(file.text));
    }
    merge_sorted_ranges(ranges)
}

fn extract_js_font_size(matched: &str) -> Option<String> {
    let raw = matched.split_once(':')?.1.trim();
    let stripped = raw.trim_matches(['"', '\'', '`']).trim().to_ascii_lowercase();
    if stripped.is_empty() || matches!(stripped.as_str(), "inherit" | "initial" | "unset") {
        return None;
    }
    if stripped.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
        return Some(format!("{stripped}px"));
    }
    Some(stripped)
}

fn extract_shorthand_font_size(matched: &str) -> Option<String> {
    let value = matched.split_once(':')?.1;
    value.split_whitespace().find_map(|token| {
        let size = token.split('/').next().unwrap_or(token).to_ascii_lowercase();
        let is_size = ["px", "rem", "em", "pt", "%"].iter().any(|unit| size.ends_with(unit)) && size.chars().next().is_some_and(|ch| ch.is_ascii_digit());
        is_size.then_some(size)
    })
}

pub fn excess_font_sizes(file: &WholeFile) -> Vec<Report> {
    if is_token_stylesheet(file) {
        return Vec::new();
    }
    let has_candidate =
        file.text.contains("text-") || file.text.contains("fontSize") || file.text.as_bytes().windows(5).any(|window| window.eq_ignore_ascii_case(b"font:") || window.eq_ignore_ascii_case(b"font-"));
    if !has_candidate {
        return Vec::new();
    }
    let ignored = ignored_ranges(file);
    let mut distinct = HashSet::new();
    for range in CSS_FONT_SIZE.ranges_in(file.text) {
        if ranges_contain_offset(&ignored, range.start) {
            continue;
        }
        if let Some((_, raw)) = file.text[range].split_once(':') {
            let lowered = raw.trim().to_ascii_lowercase();
            let value = lowered.strip_suffix("!important").unwrap_or(&lowered).trim();
            if !value.is_empty() && !matches!(value, "inherit" | "initial" | "unset") {
                distinct.insert(value.to_owned());
            }
        }
    }
    for range in JS_FONT_SIZE.ranges_in(file.text) {
        if !ranges_contain_offset(&ignored, range.start)
            && let Some(value) = extract_js_font_size(&file.text[range])
        {
            distinct.insert(value);
        }
    }
    for range in CSS_FONT_SHORTHAND.ranges_in(file.text) {
        if !ranges_contain_offset(&ignored, range.start)
            && let Some(value) = extract_shorthand_font_size(&file.text[range])
        {
            distinct.insert(value);
        }
    }
    for range in TAILWIND_FONT_SIZE.ranges_in(file.text) {
        if !ranges_contain_offset(&ignored, range.start) {
            distinct.insert(file.text[range].to_ascii_lowercase());
        }
    }
    let count = distinct.len();
    let excess = count.saturating_sub(MAX_DISTINCT_FONT_SIZES);
    if excess == 0 {
        return Vec::new();
    }
    vec![Report { count: excess, shown: format!("the file uses {count} distinct font sizes, the limit is {MAX_DISTINCT_FONT_SIZES}") }]
}
