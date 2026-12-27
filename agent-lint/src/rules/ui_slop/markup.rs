use super::css::is_in_comment;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::rules::button_labels::attributes::attributes_in;
use crate::rules::button_labels::buttons::{Shape, Tag};
use crate::rules::button_labels::markup_tags::tags_in;
use crate::source::masked::MaskedText;
use crate::source::syntax::{Place, SyntaxTree};
use std::ops::Range;

static ICON_NAME: Pattern = Pattern::new(r"^(?:[Ii]con|svg)$|[-_]icon$|[a-z0-9]Icon$");
static TAILWIND_ICON_NUDGE: Pattern = Pattern::new(r"^-?(?:mt|top|translate-y)-(?:px|0\.5|1|1\.5|\[-?\d+(?:\.\d+)?px\])$");
static CSS_ICON_NUDGE: Pattern = Pattern::new(r"(?:margin-top|(?<![\w-])top)\s*:\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px|translateY\(\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px");
static STYLE_OBJECT_ICON_NUDGE: Pattern = Pattern::new(r#"(?:marginTop|(?<![\w-])top)\s*:\s*(?:-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)(?![\w.%])|["'`]-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px)"#);
static OUT_OF_FLOW_POSITION: Pattern = Pattern::new(r#"position\s*:\s*["'`]?(?:absolute|fixed)\b"#);
static PILCROW_SYMBOL: Pattern = Pattern::new(r"(?i)\u{00B6}|&(?:para|#0*182|#x0*b6);");
static SECTION_SYMBOL: Pattern = Pattern::new(r"(?i)\u{00A7}|&(?:sect|#0*167|#x0*a7);");
static MARKDOWN_HEADING_LINE: Pattern = Pattern::new(r"(?m)^[ \t]*#{1,6}[ \t]+[^\n]*");
static HTML_TAG_HINT: Pattern = Pattern::new(r"<(?:/?[A-Za-z][^>]*|/?\$\{[^}]+\}[^>]*)>");
const MAX_CONCAT_BYTES: usize = 16_384;
const VOID_TAGS: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
const NON_PLACEHOLDER_TAGS: [&str; 16] = ["img", "svg", "path", "circle", "rect", "line", "polygon", "input", "button", "a", "hr", "br", "video", "audio", "iframe", "canvas"];
const CONTENT_ATTRS: [&str; 12] = ["label", "text", "aria-label", "title", "alt", "src", "content", "children", "value", "placeholder", "icon", "name"];
const HEADING_TAGS: [&str; 6] = ["h1", "h2", "h3", "h4", "h5", "h6"];
static DOT_SIZE_CLASS: Pattern = Pattern::new(r"^(?:h|w|size)-(?:1|1\.5|2|2\.5|3|3\.5|px)$");
static CHROMATIC_BG_CLASS: Pattern = Pattern::new(r"^bg-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}\b");
static PLACEHOLDER_SIZE_CUE: Pattern = Pattern::new(r"(?<![\w-])(?:h|w|min-h|min-w|size)-(?:\d|full|\[)|(?i)\b(?:width|height)\s*:");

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

fn has_interactive_variant(token: &str) -> bool {
    let cleaned = token.trim_start_matches('!');
    let Some((prefix, _)) = cleaned.rsplit_once(':') else {
        return false;
    };
    prefix.split(':').any(|segment| {
        matches!(segment, "hover" | "focus" | "focus-visible" | "focus-within" | "active")
            || segment.ends_with("-hover")
            || segment.ends_with("-focus")
            || segment.ends_with("-focus-visible")
            || segment.ends_with("-focus-within")
            || segment.ends_with("-active")
    })
}

fn strip_variant_prefix(token: &str) -> &str {
    token.trim_start_matches('!').rsplit(':').next().unwrap_or(token)
}

fn is_top_nudge(text: &str) -> bool {
    text.starts_with("top") || text.starts_with("-top")
}

fn is_void_tag(name: &str) -> bool {
    VOID_TAGS.iter().any(|tag| name.eq_ignore_ascii_case(tag))
}

fn text_chunk_has_visible_text(chunk: &str) -> bool {
    let mut rest = chunk;
    while let Some(open) = rest.find("<!--") {
        if !rest[..open].trim().is_empty() {
            return true;
        }
        let Some(close) = rest[open + 4..].find("-->") else {
            return false;
        };
        rest = &rest[open + 4 + close + 3..];
    }
    !rest.trim().is_empty()
}

fn is_skeleton_tag_shape(tag: &Tag<'_>) -> bool {
    if NON_PLACEHOLDER_TAGS.iter().any(|name| tag.name.eq_ignore_ascii_case(name)) || ICON_NAME.matches(tag.name) {
        return false;
    }
    let attributes = attributes_in(tag.attributes);
    if attributes.iter().any(|attr| CONTENT_ATTRS.iter().any(|blocked| attr.name.eq_ignore_ascii_case(blocked))) {
        return false;
    }
    let class_value = attributes.iter().find(|attr| attr.name == "class" || attr.name == "className").map_or("", |attr| attr.value);
    let tokens: Vec<&str> = class_value.split(|ch: char| ch.is_whitespace() || "\"'`{}(),".contains(ch)).filter(|token| !token.is_empty()).collect();
    let is_rounded_full = tokens.iter().any(|token| strip_variant_prefix(token) == "rounded-full");
    let has_dot_size = tokens.iter().any(|token| DOT_SIZE_CLASS.matches(strip_variant_prefix(token)));
    let has_chromatic_bg = tokens.iter().any(|token| CHROMATIC_BG_CLASS.matches(strip_variant_prefix(token)));
    if (is_rounded_full && has_dot_size) || has_chromatic_bg {
        return false;
    }
    !tag.name.eq_ignore_ascii_case("span") || PLACEHOLDER_SIZE_CUE.matches(tag.attributes)
}

fn empty_containers_in(text: &str, tags: &[Tag<'_>]) -> Vec<bool> {
    let mut is_empty = vec![false; tags.len()];
    let mut stack: Vec<(usize, bool)> = Vec::new();
    let mut cursor = 0_usize;
    for (index, tag) in tags.iter().enumerate() {
        let gap_has_text = !stack.is_empty() && text_chunk_has_visible_text(&text[cursor..tag.range.start]);
        if let Some(top) = stack.last_mut() {
            top.1 |= gap_has_text;
        }
        cursor = tag.range.end;
        if tag.shape == Shape::Closing {
            if let Some((open_index, has_content)) = stack.pop() {
                is_empty[open_index] = !has_content;
            }
            continue;
        }
        if let Some(top) = stack.last_mut() {
            top.1 = true;
        }
        if tag.shape == Shape::SelfClosing || is_void_tag(tag.name) {
            is_empty[index] = true;
            continue;
        }
        stack.push((index, false));
    }
    is_empty
}

pub(super) struct SkeletonTags<'source> {
    tags: Vec<Tag<'source>>,
    is_empty_skeleton: Vec<bool>,
}

impl<'source> SkeletonTags<'source> {
    pub(super) fn empty() -> Self {
        Self { tags: Vec::new(), is_empty_skeleton: Vec::new() }
    }

    pub(super) fn of(text: &'source str) -> Self {
        let tags = tags_in(text);
        let is_empty = empty_containers_in(text, &tags);
        let is_empty_skeleton = tags.iter().enumerate().map(|(index, tag)| is_empty[index] && is_skeleton_tag_shape(tag)).collect();
        Self { tags, is_empty_skeleton }
    }

    pub(super) fn is_skeleton_pulse(&self, range: &Range<usize>) -> bool {
        let index = self.tags.partition_point(|tag| tag.range.end <= range.start);
        self.tags.get(index).is_some_and(|tag| tag.shape != Shape::Closing && tag.range.start <= range.start && range.end <= tag.range.end && self.is_empty_skeleton[index])
    }
}

fn heading_level_index(name: &str) -> Option<usize> {
    HEADING_TAGS.iter().position(|heading| name.eq_ignore_ascii_case(heading))
}

pub(super) fn merge_sorted_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

fn is_within_merged(ranges: &[Range<usize>], target: &Range<usize>) -> bool {
    let index = ranges.partition_point(|range| range.end < target.end);
    ranges.get(index).is_some_and(|range| range.start <= target.start && target.end <= range.end)
}

fn heading_ranges_in(masked: &MaskedText, tags: &[Tag<'_>]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut open_starts: [Vec<usize>; 6] = Default::default();
    for tag in tags {
        let Some(level) = heading_level_index(tag.name) else {
            continue;
        };
        if tag.shape == Shape::Opening {
            open_starts[level].push(tag.range.end);
            continue;
        }
        if tag.shape == Shape::Closing
            && let Some(start) = open_starts[level].pop()
        {
            ranges.push(start..tag.range.start);
        }
    }
    if masked.language == Language::Mdx {
        ranges.extend(MARKDOWN_HEADING_LINE.ranges_in(masked.text));
    }
    merge_sorted_ranges(ranges)
}

fn icon_tag_nudge_offsets(masked: &MaskedText, tags: &[Tag<'_>]) -> Vec<usize> {
    if matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    for tag in tags {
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
            !has_interactive_variant(token) && TAILWIND_ICON_NUDGE.matches(base) && !(is_out_of_flow && is_top_nudge(base))
        });
        let has_style_nudge =
            [&CSS_ICON_NUDGE, &STYLE_OBJECT_ICON_NUDGE].iter().any(|pattern| pattern.ranges_in(style_value).into_iter().any(|found| !(is_out_of_flow && is_top_nudge(&style_value[found]))));
        if has_tailwind_nudge || has_style_nudge {
            offsets.push(tag.range.start);
        }
    }
    offsets
}

fn is_html_string(text: &str) -> bool {
    text.contains('<') && HTML_TAG_HINT.matches(text)
}

fn is_styled_or_css_callee(callee: Place<'_>) -> bool {
    let text = callee.text().trim();
    text == "css" || text == "html" || text == "styled" || text.starts_with("styled.") || text.starts_with("styled(")
}

fn has_plus_parent(place: Place<'_>) -> bool {
    let mut current = place.parent();
    for _ in 0..8 {
        let Some(parent) = current else {
            return false;
        };
        if parent.kind() == "parenthesized_expression" {
            current = parent.parent();
            continue;
        }
        return parent.kind() == "binary_expression" && parent.operator() == Some("+");
    }
    false
}

fn is_html_concat(expression: Place<'_>) -> bool {
    if !expression.text().contains('<') {
        return false;
    }
    let mut stack = vec![expression];
    let mut pieces: Vec<&str> = Vec::new();
    let mut total_bytes = 0_usize;
    while let Some(node) = stack.pop() {
        if node.kind() == "parenthesized_expression" {
            stack.extend(node.children().filter(|child| child.is_named()));
            continue;
        }
        if node.kind() == "binary_expression" && node.operator() == Some("+") {
            stack.extend(node.field("right"));
            stack.extend(node.field("left"));
            continue;
        }
        if !matches!(node.kind(), "string" | "template_string") {
            pieces.push(" ");
            continue;
        }
        let literal = node.text();
        if is_html_string(literal) {
            return true;
        }
        let inner = literal.trim_matches(['"', '\'', '`']);
        if total_bytes + inner.len() <= MAX_CONCAT_BYTES {
            total_bytes += inner.len();
            pieces.push(inner);
        }
    }
    pieces.len() >= 2 && is_html_string(&pieces.concat())
}

fn call_markup_range(call: Place<'_>) -> Option<Range<usize>> {
    let callee = call.field("function")?;
    if call.children().any(|child| child.kind() == "template_string") && is_styled_or_css_callee(callee) {
        return Some(call.range());
    }
    if callee.kind() != "member_expression" {
        return None;
    }
    let method = callee.field("property").map(Place::text)?;
    let object = callee.field("object")?;
    if method == "join" && object.kind() == "array" && object.children().any(|child| matches!(child.kind(), "string" | "template_string") && is_html_string(child.text())) {
        return Some(object.range());
    }
    if method != "concat" {
        return None;
    }
    let receiver_is_html = matches!(object.kind(), "string" | "template_string") && is_html_string(object.text());
    let arg_is_html = call.field("arguments").is_some_and(|args| args.children().any(|child| matches!(child.kind(), "string" | "template_string") && is_html_string(child.text())));
    (receiver_is_html || arg_is_html).then(|| call.range())
}

fn collect_html_variables<'source>(tree: &'source SyntaxTree<'source>) -> std::collections::HashSet<&'source str> {
    let mut names = std::collections::HashSet::new();
    for place in tree.places() {
        let (target, value) = match place.kind() {
            "variable_declarator" => (place.field("name"), place.field("value")),
            "assignment_expression" | "augmented_assignment_expression" => (place.field("left"), place.field("right")),
            _ => continue,
        };
        if let (Some(name), Some(rhs)) = (target, value)
            && name.kind() == "identifier"
            && is_html_string(rhs.text())
        {
            names.insert(name.text());
        }
    }
    names
}

fn script_markup_ranges_in_tree(tree: &SyntaxTree<'_>) -> Vec<Range<usize>> {
    let html_variables = collect_html_variables(tree);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for place in tree.places() {
        let range = place.range();
        if ranges.last().is_some_and(|earlier| range.start < earlier.end) {
            continue;
        }
        let added = match place.kind() {
            "string" | "template_string" if is_html_string(place.text()) => Some(range),
            "binary_expression" if place.operator() == Some("+") && !has_plus_parent(place) && is_html_concat(place) => Some(range),
            "call_expression" => call_markup_range(place),
            "augmented_assignment_expression" if place.operator() == Some("+=") && place.field("left").is_some_and(|left| left.kind() == "identifier" && html_variables.contains(left.text())) => {
                place.field("right").map(Place::range)
            }
            _ => None,
        };
        if let Some(found) = added {
            ranges.push(found);
        }
    }
    merge_sorted_ranges(ranges)
}

fn script_markup_ranges(masked: &MaskedText) -> Option<Vec<Range<usize>>> {
    if masked.language != Language::TypeScript {
        return None;
    }
    if !masked.text.contains('<') && !masked.text.contains("styled") && !masked.text.contains("css`") {
        return Some(Vec::new());
    }
    if let Some(grammar) = Language::TypeScript.grammar()
        && let Some(ranges) = SyntaxTree::read(masked.text, &grammar, masked.file_kinds, script_markup_ranges_in_tree)
    {
        return Some(ranges);
    }
    Some(masked.strings().filter(|range| is_html_string(&masked.text[(*range).clone()])).cloned().collect())
}

fn is_in_markup_surface(offset: usize, script_ranges: Option<&[Range<usize>]>) -> bool {
    let Some(ranges) = script_ranges else {
        return true;
    };
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
}

pub fn markup_slop_in(masked: &MaskedText) -> Vec<usize> {
    let tags = if matches!(masked.language, Language::Css | Language::NestedCss) { Vec::new() } else { tags_in(masked.text) };
    let script_ranges = script_markup_ranges(masked);
    let mut offsets: Vec<usize> = emoji_offsets(masked).into_iter().filter(|offset| is_in_markup_surface(*offset, script_ranges.as_deref())).collect();
    for range in PILCROW_SYMBOL.ranges_in(masked.text) {
        if !is_in_comment(masked, &range) && is_in_markup_surface(range.start, script_ranges.as_deref()) {
            offsets.push(range.start);
        }
    }
    let section_ranges = SECTION_SYMBOL.ranges_in(masked.text);
    if !section_ranges.is_empty() {
        let is_stylesheet = matches!(masked.language, Language::Css | Language::NestedCss);
        let headings = if is_stylesheet { Vec::new() } else { heading_ranges_in(masked, &tags) };
        for range in section_ranges {
            if !is_in_comment(masked, &range) && (is_stylesheet || is_within_merged(&headings, &range)) && is_in_markup_surface(range.start, script_ranges.as_deref()) {
                offsets.push(range.start);
            }
        }
    }
    offsets.extend(icon_tag_nudge_offsets(masked, &tags));
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}
