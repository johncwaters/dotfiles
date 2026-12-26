use crate::language::{Language, extension_of, file_name_of};
use crate::pattern::Pattern;
use crate::rule::{Report, WholeFile};
use crate::source::masked::MaskedText;
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

const MAX_DISTINCT_FONT_SIZES: usize = 4;
const TOKEN_PATH_WORDS: [&str; 4] = ["token", "theme", "brand", "design"];
const STYLESHEET_EXTENSIONS: [&str; 3] = ["css", "scss", "less"];

static TRANSITION_ALL: Pattern = Pattern::new(r"(?<![\w-])transition-all\b|transition\s*:\s*all\b");
static HOVER_SCALE_CLASS: Pattern = Pattern::new(r"(?<![\w-])(?:group-)?hover:scale-\d");
static LOOPING_PULSE_CLASS: Pattern = Pattern::new(r"(?<![\w-])animate-(?:(?:pulse|ping|bounce)\b|\[(?:pulse|ping|bounce)[_\]])");
static GRADIENT_TEXT: Pattern = Pattern::new(r"(?<![\w-])bg-clip-text\b|(?:-webkit-)?background-clip\s*:\s*text\b");
static HEAVY_WEIGHT: Pattern = Pattern::new(r"font-weight\s*:\s*(?:800|900|extrabold|black)\b|(?<![\w-])font-(?:extrabold|black)\b");
static TAILWIND_COLORED_SHADOW: Pattern = Pattern::new(
    r"(?<![\w-])shadow-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}\b",
);
static ZERO_OFFSET_SHADOW: Pattern = Pattern::new(
    r#"(?i)(?:box-shadow|text-shadow)\s*:\s*0(?:px)?\s+0(?:px)?\s+[1-9][^;}"']*|drop-shadow\(\s*0(?:px)?\s+0(?:px)?\s+[1-9][^)]*\)|shadow-\[0_0_[1-9][^\]]*\]"#,
);
static SHADOW_COLOR: Pattern = Pattern::new(r"(?i)rgba?\(([^)]*)\)|#([0-9a-f]{3,8})\b|hsla?\(([^)]*)\)");
static OFF_GRID_ARBITRARY_PX: Pattern = Pattern::new(concat!(
    r"(?<![\w-])(?:-?(?:m|mt|mb|ml|mr|mx|my|ms|me|p|pt|pb|pl|pr|px|py|ps|pe|top|bottom|left|right|inset|inset-x|inset-y|translate-x|translate-y)",
    r"|gap|gap-x|gap-y|space-x|space-y|w|h|min-w|min-h|max-w|max-h|size)-\[(\d+(?:\.\d+)?)px\]"
));
static HOVER_SELECTOR: Pattern = Pattern::new(r":hover\b");
static HOVER_SCALE_DECL: Pattern = Pattern::new(r"transform\s*:\s*scale\(\s*1\.\d|(?<![\w-])scale\s*:\s*1\.\d");
static PULSE_ANIMATION_DECL: Pattern = Pattern::new(r#"(?i)animation(?:-name)?\s*:\s*["'`]?[^;}"']*\b(?:pulse|ping|bounce)\b[^;}"']*"#);
static INFINITE_WORD: Pattern = Pattern::new(r"\binfinite\b");
static ICON_NAME: Pattern = Pattern::new(r"^(?:[Ii]con|svg)$|[-_]icon$|[a-z0-9]Icon$");
static OUT_OF_FLOW_POSITION: Pattern = Pattern::new(r#"position\s*:\s*["'`]?(?:absolute|fixed)\b"#);
static CSS_ICON_NUDGE: Pattern = Pattern::new(
    r"(?:margin-top|(?<![\w-])top)\s*:\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px|translateY\(\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px",
);
static CSS_FONT_SIZE: Pattern = Pattern::new(r#"(?i)(?<![\w-])font-size\s*:\s*([^;}"'\n]+)"#);
static TAILWIND_FONT_SIZE: Pattern = Pattern::new(r"(?<![\w-])text-(?:xs|sm|base|lg|[2-9]?xl|\[\d+(?:\.\d+)?(?:px|rem|em)\])(?![\w-])");
static CSS_CUSTOM_FONT_TOKEN: Pattern = Pattern::new(r"(?i)--(?:type|font-size)-[a-z0-9-]+\s*:\s*\d+(?:\.\d+)?(?:px|rem|em)\b");
static CSS_COMMENT: Pattern = Pattern::new(r"/\*[\s\S]*?\*/");
static HTML_COMMENT: Pattern = Pattern::new(r"<!--[\s\S]*?-->");
static LINE_COMMENT: Pattern = Pattern::new(r"(?m)//[^\n]*");
static FENCED_CODE: Pattern = Pattern::new(r"(?ms)^```[^\n]*\n[\s\S]*?^```");

pub(crate) fn is_in_comment(masked: &MaskedText, range: &Range<usize>) -> bool {
    masked.code[range.clone()].bytes().all(|byte| byte.is_ascii_whitespace())
}

fn contains_skeleton(text: &str) -> bool {
    text.as_bytes().windows(8).any(|window| window.eq_ignore_ascii_case(b"skeleton"))
}

fn is_neutral_rgb(arguments: &str) -> bool {
    let numbers: Vec<f64> = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty()).filter_map(|part| part.parse::<f64>().ok()).collect();
    numbers.len() >= 3 && (numbers[0] - numbers[1]).abs() < f64::EPSILON && (numbers[1] - numbers[2]).abs() < f64::EPSILON
}

fn is_neutral_hex(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    if bytes.len() <= 4 && bytes.len() >= 3 {
        return bytes[0].eq_ignore_ascii_case(&bytes[1]) && bytes[1].eq_ignore_ascii_case(&bytes[2]);
    }
    if bytes.len() >= 6 {
        return bytes[0..2].eq_ignore_ascii_case(&bytes[2..4]) && bytes[2..4].eq_ignore_ascii_case(&bytes[4..6]);
    }
    true
}

fn is_neutral_hsl(arguments: &str) -> bool {
    let mut parts = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty());
    let _hue = parts.next();
    parts.next().is_some_and(|saturation| saturation == "0%" || saturation == "0")
}

fn is_colored_shadow(shadow_text: &str) -> bool {
    let Some(range) = SHADOW_COLOR.ranges_in(shadow_text).into_iter().next() else {
        return false;
    };
    let color = &shadow_text[range];
    let lowered = color.to_ascii_lowercase();
    if let Some(hex) = lowered.strip_prefix('#') {
        return !is_neutral_hex(hex);
    }
    let Some(inner) = lowered.find('(').and_then(|open| lowered.rfind(')').map(|close| &lowered[open + 1..close])) else {
        return false;
    };
    if lowered.starts_with("hsl") {
        return !is_neutral_hsl(inner);
    }
    !is_neutral_rgb(inner)
}

fn off_grid_pixel_offsets(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for range in OFF_GRID_ARBITRARY_PX.ranges_in(masked.text) {
        if is_in_comment(masked, &range) {
            continue;
        }
        let matched = &masked.text[range.clone()];
        let Some(bracket_start) = matched.find('[') else {
            continue;
        };
        let Some(px_text) = matched[bracket_start + 1..].strip_suffix("px]") else {
            continue;
        };
        if let Ok(pixels) = px_text.parse::<f64>()
            && pixels > 2.0
            && (pixels % 4.0).abs() > f64::EPSILON
        {
            offsets.push(range.start);
        }
    }
    offsets
}

fn strip_pattern<'text>(text: Cow<'text, str>, pattern: &Pattern, needle: &str) -> Cow<'text, str> {
    if !text.contains(needle) {
        return text;
    }
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    for range in pattern.ranges_in(&text) {
        output.push_str(&text[cursor..range.start]);
        output.push(' ');
        cursor = range.end;
    }
    output.push_str(&text[cursor..]);
    Cow::Owned(output)
}

fn selector_subject_names_icon(selector: &str) -> bool {
    let cleaned = strip_pattern(Cow::Borrowed(selector), &CSS_COMMENT, "/*");
    cleaned.split(',').any(|complex| {
        let subject = complex.trim().split(|ch: char| ch.is_whitespace() || ">+~".contains(ch)).next_back().unwrap_or("");
        subject.split(['.', '#']).filter(|part| !part.is_empty()).any(|part| {
            let ident = part.split([':', '[']).next().unwrap_or("");
            ICON_NAME.matches(ident)
        })
    })
}

struct CssBlock {
    selector: Range<usize>,
    body: Range<usize>,
}

fn css_blocks_in(code: &str) -> Vec<CssBlock> {
    let mut blocks = Vec::new();
    let mut open_stack: Vec<(Range<usize>, usize)> = Vec::new();
    let mut header_start = 0;
    for (index, byte) in code.bytes().enumerate() {
        match byte {
            b';' => header_start = index + 1,
            b'{' => {
                open_stack.push((header_start..index, index + 1));
                header_start = index + 1;
            }
            b'}' => {
                if let Some((selector, body_start)) = open_stack.pop() {
                    blocks.push(CssBlock { selector, body: body_start..index });
                }
                header_start = index + 1;
            }
            _ => {}
        }
    }
    blocks
}

fn uncommented_offsets(masked: &MaskedText, pattern: &Pattern, body: &str, body_offset: usize) -> Vec<usize> {
    pattern
        .ranges_in(body)
        .into_iter()
        .filter(|found| !is_in_comment(masked, &(body_offset + found.start..body_offset + found.end)))
        .map(|found| body_offset + found.start)
        .collect()
}

fn css_icon_nudge_offsets(masked: &MaskedText, selector: &str, body: &str, body_offset: usize) -> Vec<usize> {
    if !selector_subject_names_icon(selector) {
        return Vec::new();
    }
    let is_out_of_flow = OUT_OF_FLOW_POSITION.ranges_in(body).into_iter().any(|pos| !is_in_comment(masked, &(body_offset + pos.start..body_offset + pos.end)));
    CSS_ICON_NUDGE
        .ranges_in(body)
        .into_iter()
        .filter(|nudge| !is_in_comment(masked, &(body_offset + nudge.start..body_offset + nudge.end)))
        .filter(|nudge| !(is_out_of_flow && body[nudge.clone()].starts_with("top")))
        .map(|nudge| body_offset + nudge.start)
        .collect()
}

fn css_block_slop_in(masked: &MaskedText) -> Vec<usize> {
    if !matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    for block in css_blocks_in(&masked.code) {
        let selector = &masked.text[block.selector];
        let body_offset = block.body.start;
        let body = &masked.text[block.body];
        if HOVER_SELECTOR.matches(selector) {
            offsets.extend(uncommented_offsets(masked, &HOVER_SCALE_DECL, body, body_offset));
        }
        if INFINITE_WORD.matches(body) && !contains_skeleton(selector) && !contains_skeleton(body) {
            offsets.extend(uncommented_offsets(masked, &PULSE_ANIMATION_DECL, body, body_offset));
        }
        offsets.extend(css_icon_nudge_offsets(masked, selector, body, body_offset));
    }
    offsets
}

fn looping_pulse_class_offsets(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut cached_line: Option<(usize, bool)> = None;
    for range in LOOPING_PULSE_CLASS.ranges_in(masked.text) {
        if is_in_comment(masked, &range) {
            continue;
        }
        let line_start = masked.text[..range.start].rfind('\n').map_or(0, |index| index + 1);
        let is_skeleton = match cached_line {
            Some((cached_start, value)) if cached_start == line_start => value,
            _ => {
                let line_end = masked.text[range.end..].find('\n').map_or(masked.text.len(), |index| range.end + index);
                let value = contains_skeleton(&masked.text[line_start..line_end]);
                cached_line = Some((line_start, value));
                value
            }
        };
        if !is_skeleton {
            offsets.push(range.start);
        }
    }
    offsets
}

pub fn style_slop_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for pattern in [&TRANSITION_ALL, &HOVER_SCALE_CLASS, &GRADIENT_TEXT, &HEAVY_WEIGHT, &TAILWIND_COLORED_SHADOW] {
        for range in pattern.ranges_in(masked.text) {
            if !is_in_comment(masked, &range) {
                offsets.push(range.start);
            }
        }
    }
    offsets.extend(looping_pulse_class_offsets(masked));
    if !matches!(masked.language, Language::Css | Language::NestedCss) {
        for range in PULSE_ANIMATION_DECL.ranges_in(masked.text) {
            let matched = &masked.text[range.clone()];
            if !is_in_comment(masked, &range) && INFINITE_WORD.matches(matched) && !contains_skeleton(matched) {
                offsets.push(range.start);
            }
        }
    }
    for range in ZERO_OFFSET_SHADOW.ranges_in(masked.text) {
        if !is_in_comment(masked, &range) && is_colored_shadow(&masked.text[range.clone()]) {
            offsets.push(range.start);
        }
    }
    offsets.extend(off_grid_pixel_offsets(masked));
    offsets.extend(css_block_slop_in(masked));
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}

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
    ranges.sort_unstable_by_key(|range| range.start);
    ranges
}

fn is_ignored_offset(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
}

pub fn excess_font_sizes(file: &WholeFile) -> Vec<Report> {
    if is_token_stylesheet(file) {
        return Vec::new();
    }
    let has_candidate = file.text.contains("text-") || file.text.as_bytes().windows(9).any(|window| window.eq_ignore_ascii_case(b"font-size"));
    if !has_candidate {
        return Vec::new();
    }
    let ignored = ignored_ranges(file.text);
    let mut distinct = HashSet::new();
    for range in CSS_FONT_SIZE.ranges_in(file.text) {
        if is_ignored_offset(&ignored, range.start) {
            continue;
        }
        let matched = &file.text[range];
        if let Some(colon) = matched.find(':') {
            let value = matched[colon + 1..].trim().to_ascii_lowercase();
            if !value.is_empty() && !matches!(value.as_str(), "inherit" | "initial" | "unset") {
                distinct.insert(value);
            }
        }
    }
    for range in TAILWIND_FONT_SIZE.ranges_in(file.text) {
        if !is_ignored_offset(&ignored, range.start) {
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
