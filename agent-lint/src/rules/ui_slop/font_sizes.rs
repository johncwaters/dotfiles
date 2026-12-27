use crate::language::{extension_of, file_name_of};
use crate::pattern::Pattern;
use crate::rule::{Report, WholeFile};
use crate::text::{merge_sorted_ranges, ranges_contain_offset};
use std::collections::HashSet;
use std::ops::Range;

const MAX_DISTINCT_FONT_SIZES: usize = 4;
const TOKEN_PATH_WORDS: [&str; 4] = ["token", "theme", "brand", "design"];
const STYLESHEET_EXTENSIONS: [&str; 3] = ["css", "scss", "less"];

static CSS_FONT_SIZE: Pattern = Pattern::new(r#"(?i)(?<![\w-])font-size\s*:\s*([^;}"'\n]+)"#);
static JS_FONT_SIZE: Pattern = Pattern::new(r#"(?<![\w-])fontSize\s*:\s*(?:\d+(?:\.\d+)?|["'`][^"'`\n]+["'`])"#);
static CSS_FONT_SHORTHAND: Pattern = Pattern::new(r#"(?i)(?<![\w-])font\s*:\s*([^;}"'\n]+)"#);
static TAILWIND_FONT_SIZE: Pattern = Pattern::new(r"(?<![\w-])text-(?:xs|sm|base|lg|[2-9]?xl|\[\d+(?:\.\d+)?(?:px|rem|em)\])(?![\w-])");
static CSS_CUSTOM_FONT_TOKEN: Pattern = Pattern::new(r"(?i)--(?:type|font-size)-[a-z0-9-]+\s*:\s*\d+(?:\.\d+)?(?:px|rem|em)\b");
static CSS_COMMENT: Pattern = Pattern::new(r"/\*[\s\S]*?\*/");
static HTML_COMMENT: Pattern = Pattern::new(r"<!--[\s\S]*?-->");
static LINE_COMMENT: Pattern = Pattern::new(r"(?m)//[^\n]*");
static FENCED_CODE: Pattern = Pattern::new(r"(?ms)^```[^\n]*\n[\s\S]*?^```");

fn is_token_stylesheet(file: &WholeFile) -> bool {
    let is_stylesheet = extension_of(file.path).is_some_and(|ext| STYLESHEET_EXTENSIONS.contains(&ext.as_str()));
    if !is_stylesheet {
        return false;
    }
    let lowered_name = file_name_of(file.path).to_ascii_lowercase();
    TOKEN_PATH_WORDS.iter().any(|word| lowered_name.contains(word)) || CSS_CUSTOM_FONT_TOKEN.matches(file.text)
}

fn ignored_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for (needle, pattern) in [("```", &FENCED_CODE), ("/*", &CSS_COMMENT), ("<!--", &HTML_COMMENT), ("//", &LINE_COMMENT)] {
        if text.contains(needle) {
            ranges.extend(pattern.ranges_in(text));
        }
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
    let ignored = ignored_ranges(file.text);
    let mut distinct = HashSet::new();
    for range in CSS_FONT_SIZE.ranges_in(file.text) {
        if ranges_contain_offset(&ignored, range.start) {
            continue;
        }
        if let Some((_, raw)) = file.text[range].split_once(':') {
            let value = raw.trim().to_ascii_lowercase();
            if !value.is_empty() && !matches!(value.as_str(), "inherit" | "initial" | "unset") {
                distinct.insert(value);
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
