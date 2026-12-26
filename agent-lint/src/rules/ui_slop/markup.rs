use super::css::is_in_comment;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::rules::button_labels::attributes::attributes_in;
use crate::rules::button_labels::buttons::Shape;
use crate::rules::button_labels::markup_tags::tags_in;
use crate::source::masked::MaskedText;

static ICON_NAME: Pattern = Pattern::new(r"^(?:[Ii]con|svg)$|[-_]icon$|[a-z0-9]Icon$");
static TAILWIND_ICON_NUDGE: Pattern = Pattern::new(r"^-?(?:mt|top|translate-y)-(?:px|0\.5|1|1\.5|\[-?\d+(?:\.\d+)?px\])$");
static CSS_ICON_NUDGE: Pattern = Pattern::new(
    r"(?:margin-top|(?<![\w-])top)\s*:\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px|translateY\(\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px",
);
static STYLE_OBJECT_ICON_NUDGE: Pattern = Pattern::new(
    r#"(?:marginTop|(?<![\w-])top)\s*:\s*(?:-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)(?![\w.%])|["'`]-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px)"#,
);
static OUT_OF_FLOW_POSITION: Pattern = Pattern::new(r#"position\s*:\s*["'`]?(?:absolute|fixed)\b"#);
static DECORATIVE_SYMBOL: Pattern = Pattern::new(r"(?i)[\u{00B6}\u{00A7}]|&(?:para|sect|#0*182|#0*167|#x0*b6|#x0*a7);");

fn is_emoji_char(ch: char) -> bool {
    let code = ch as u32;
    matches!(
        code,
        0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F004
            | 0x1F0CF
            | 0x1F18E
            | 0x1F191..=0x1F19A
            | 0x1F1E6..=0x1F1FF
            | 0x1F201..=0x1F202
            | 0x1F21A
            | 0x1F22F
            | 0x1F232..=0x1F23A
            | 0x1F250..=0x1F251
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1FAFF
    )
}

fn emoji_offsets(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    let mut chars = masked.text.char_indices().peekable();
    while let Some((byte_offset, ch)) = chars.next() {
        let next_is_variation_selector = chars.peek().is_some_and(|(_, next)| *next == '\u{FE0F}');
        if !is_emoji_char(ch) && !(next_is_variation_selector && (ch as u32) >= 0x2600) {
            continue;
        }
        let end = byte_offset + ch.len_utf8();
        if !is_in_comment(masked, &(byte_offset..end)) {
            offsets.push(byte_offset);
        }
    }
    offsets
}

fn strip_variant_prefix(token: &str) -> &str {
    token.trim_start_matches('!').rsplit(':').next().unwrap_or(token)
}

fn is_top_nudge(text: &str) -> bool {
    text.starts_with("top") || text.starts_with("-top")
}

fn icon_tag_nudge_offsets(masked: &MaskedText) -> Vec<usize> {
    if matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    for tag in tags_in(masked.text) {
        if tag.shape == Shape::Closing || is_in_comment(masked, &tag.range) {
            continue;
        }
        let attributes = attributes_in(tag.attributes);
        let class_value = attributes.iter().find(|attr| attr.name == "class" || attr.name == "className").map_or("", |attr| attr.value);
        let class_tokens: Vec<&str> = class_value.split(|ch: char| ch.is_whitespace() || "\"'`{}(),".contains(ch)).filter(|token| !token.is_empty()).collect();
        let is_icon = ICON_NAME.matches(tag.name) || class_tokens.iter().any(|token| ICON_NAME.matches(token));
        if !is_icon {
            continue;
        }
        let style_value = attributes.iter().find(|attr| attr.name == "style").map_or("", |attr| attr.value);
        let is_out_of_flow = class_tokens.contains(&"absolute") || class_tokens.contains(&"fixed") || OUT_OF_FLOW_POSITION.matches(style_value);
        let has_tailwind_nudge = class_tokens.iter().any(|token| {
            let base = strip_variant_prefix(token);
            TAILWIND_ICON_NUDGE.matches(base) && !(is_out_of_flow && is_top_nudge(base))
        });
        let has_style_nudge = [&CSS_ICON_NUDGE, &STYLE_OBJECT_ICON_NUDGE].iter().any(|pattern| {
            pattern.ranges_in(style_value).into_iter().any(|found| !(is_out_of_flow && is_top_nudge(&style_value[found])))
        });
        if has_tailwind_nudge || has_style_nudge {
            offsets.push(tag.range.start);
        }
    }
    offsets
}

pub fn markup_slop_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = emoji_offsets(masked);
    for range in DECORATIVE_SYMBOL.ranges_in(masked.text) {
        if !is_in_comment(masked, &range) {
            offsets.push(range.start);
        }
    }
    offsets.extend(icon_tag_nudge_offsets(masked));
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}
