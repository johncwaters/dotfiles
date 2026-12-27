use crate::language::Language;
use crate::source::masked::MaskedText;
use crate::text::merge_sorted_ranges;
use std::ops::Range;

pub(super) struct ChildSpan {
    pub selector_start: usize,
    pub brace_start: usize,
    pub close_end: usize,
}

pub(super) struct CssBlock {
    pub selector: Range<usize>,
    pub body: Range<usize>,
    pub parent: Option<usize>,
    pub direct_children: Vec<ChildSpan>,
}

fn is_url_call_at(bytes: &[u8], index: usize) -> bool {
    if index + 4 > bytes.len() || !bytes[index..index + 4].eq_ignore_ascii_case(b"url(") {
        return false;
    }
    index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || matches!(bytes[index - 1], b'_' | b'-'))
}

fn skip_url_token(bytes: &[u8], start: usize) -> usize {
    let mut index = start + 4;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 1 < bytes.len() {
            index += 2;
            continue;
        }
        if bytes[index] == b')' {
            return index + 1;
        }
        index += 1;
    }
    index
}

fn is_interpolation_at(bytes: &[u8], index: usize) -> bool {
    index + 1 < bytes.len() && matches!(bytes[index], b'#' | b'@') && bytes[index + 1] == b'{'
}

fn skip_interpolation_token(bytes: &[u8], start: usize) -> usize {
    let mut index = start + 2;
    let mut depth = 1_usize;
    while index < bytes.len() && depth > 0 {
        if bytes[index] == b'\\' && index + 1 < bytes.len() {
            index += 2;
            continue;
        }
        if bytes[index] == b'{' {
            depth += 1;
        }
        if bytes[index] == b'}' {
            depth -= 1;
        }
        index += 1;
    }
    index
}

fn close_css_block(blocks: &mut [CssBlock], open_stack: &mut Vec<usize>, close_index: usize) {
    let Some(block_index) = open_stack.pop() else {
        return;
    };
    blocks[block_index].body.end = close_index;
    let Some(&parent_index) = open_stack.last() else {
        return;
    };
    let span = ChildSpan { selector_start: blocks[block_index].selector.start, brace_start: blocks[block_index].body.start.saturating_sub(1), close_end: close_index + 1 };
    blocks[parent_index].direct_children.push(span);
}

pub(super) fn css_blocks_in(code: &str) -> Vec<CssBlock> {
    let bytes = code.as_bytes();
    let mut blocks: Vec<CssBlock> = Vec::new();
    let mut open_stack: Vec<usize> = Vec::new();
    let mut header_start = 0_usize;
    let mut paren_depth = 0_usize;
    let mut index = 0_usize;
    while index < bytes.len() {
        if is_url_call_at(bytes, index) {
            index = skip_url_token(bytes, index);
            continue;
        }
        if is_interpolation_at(bytes, index) {
            index = skip_interpolation_token(bytes, index);
            continue;
        }
        match bytes[index] {
            b'(' => paren_depth += 1,
            b')' => paren_depth = paren_depth.saturating_sub(1),
            b';' if paren_depth == 0 => header_start = index + 1,
            b'{' if paren_depth == 0 => {
                let block_index = blocks.len();
                blocks.push(CssBlock { selector: header_start..index, body: index + 1..bytes.len(), parent: open_stack.last().copied(), direct_children: Vec::new() });
                open_stack.push(block_index);
                header_start = index + 1;
            }
            b'}' if paren_depth == 0 => {
                close_css_block(&mut blocks, &mut open_stack, index);
                header_start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    blocks
}

fn subtract_direct_children(base: &Range<usize>, children: &[ChildSpan], should_cut_selector: bool) -> Vec<Range<usize>> {
    let mut ranges = Vec::with_capacity(children.len() + 1);
    let mut cursor = base.start;
    for child in children {
        let cut_start = if should_cut_selector { child.selector_start } else { child.brace_start }.max(base.start);
        let cut_end = child.close_end.min(base.end);
        if cut_start > cursor {
            ranges.push(cursor..cut_start);
        }
        cursor = cursor.max(cut_end);
    }
    if cursor < base.end {
        ranges.push(cursor..base.end);
    }
    ranges
}

pub(super) fn own_body_ranges(block: &CssBlock) -> Vec<Range<usize>> {
    subtract_direct_children(&block.body, &block.direct_children, false)
}

pub(super) fn own_declaration_ranges(block: &CssBlock) -> Vec<Range<usize>> {
    subtract_direct_children(&block.body, &block.direct_children, true)
}

fn contains_font_face(text: &str) -> bool {
    text.as_bytes().windows(10).any(|window| window.eq_ignore_ascii_case(b"@font-face"))
}

fn selector_is_font_face(selector: &str, is_css_file: bool) -> bool {
    let bytes = selector.trim().as_bytes();
    if is_css_file {
        return bytes.eq_ignore_ascii_case(b"@font-face");
    }
    bytes.len() >= 10
        && bytes[bytes.len() - 10..].eq_ignore_ascii_case(b"@font-face")
        && bytes[..bytes.len() - 10].last().is_none_or(|byte| byte.is_ascii_whitespace() || matches!(byte, b'"' | b'\'' | b'`' | b';' | b'}' | b'{'))
}

fn quoted_string_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0_usize;
    while index < bytes.len() {
        let quote = bytes[index];
        if !matches!(quote, b'"' | b'\'' | b'`') {
            index += 1;
            continue;
        }
        let body_start = index + 1;
        index = body_start;
        while index < bytes.len() {
            if bytes[index] == b'\\' && index + 1 < bytes.len() {
                index += 2;
                continue;
            }
            if bytes[index] == quote {
                spans.push(body_start..index);
                index += 1;
                break;
            }
            index += 1;
        }
    }
    spans
}

fn style_tag_spans(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut index = 0_usize;
    while index + 6 < bytes.len() {
        if !bytes[index..index + 6].eq_ignore_ascii_case(b"<style") || bytes.get(index + 6).is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'-') {
            index += 1;
            continue;
        }
        let Some(open_end) = bytes[index + 6..].iter().position(|byte| *byte == b'>').map(|offset| index + 6 + offset + 1) else {
            break;
        };
        let Some(close_start) = bytes[open_end..].windows(8).position(|window| window.eq_ignore_ascii_case(b"</style>")).map(|offset| open_end + offset) else {
            break;
        };
        spans.push(open_end..close_start);
        index = close_start + 8;
    }
    spans
}

fn collect_font_faces_in_slice(slice: &str, base_offset: usize, is_css_file: bool, allowed: &mut Vec<Range<usize>>) {
    if !contains_font_face(slice) {
        return;
    }
    let slice_bytes = slice.as_bytes();
    for block in css_blocks_in(slice) {
        if slice_bytes.get(block.body.end) != Some(&b'}') {
            continue;
        }
        if selector_is_font_face(&slice[block.selector.clone()], is_css_file) {
            allowed.extend(own_body_ranges(&block).into_iter().map(|range| base_offset + range.start..base_offset + range.end));
        }
    }
}

pub(super) fn font_face_ranges(masked: &MaskedText) -> Vec<Range<usize>> {
    let is_css_file = matches!(masked.language, Language::Css | Language::NestedCss);
    let source = if is_css_file { masked.code.as_str() } else { masked.text };
    if !contains_font_face(source) {
        return Vec::new();
    }
    let mut allowed = Vec::new();
    if is_css_file {
        collect_font_faces_in_slice(source, 0, true, &mut allowed);
        return merge_sorted_ranges(allowed);
    }
    for span in quoted_string_spans(source) {
        collect_font_faces_in_slice(&source[span.clone()], span.start, false, &mut allowed);
    }
    if matches!(masked.language, Language::Markup | Language::Astro) {
        for span in style_tag_spans(source) {
            collect_font_faces_in_slice(&source[span.clone()], span.start, true, &mut allowed);
        }
    }
    merge_sorted_ranges(allowed)
}

fn is_supports_header(selector: &str) -> bool {
    let trimmed = selector.trim_start();
    let Some(prefix) = trimmed.get(..9) else {
        return false;
    };
    prefix.eq_ignore_ascii_case("@supports") && trimmed[9..].bytes().next().is_some_and(|byte| byte.is_ascii_whitespace() || byte == b'(')
}

pub(super) fn supports_header_ranges(masked: &MaskedText) -> Vec<Range<usize>> {
    if !matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let has_supports = masked.code.as_bytes().windows(9).any(|window| window.eq_ignore_ascii_case(b"@supports"));
    if !has_supports {
        return Vec::new();
    }
    let blocks = css_blocks_in(&masked.code);
    if masked.language == Language::NestedCss && blocks.is_empty() {
        let mut ranges = Vec::new();
        let mut offset = 0_usize;
        for line in masked.code.split('\n') {
            if is_supports_header(line) {
                ranges.push(offset..offset + line.len());
            }
            offset += line.len() + 1;
        }
        return ranges;
    }
    let ranges: Vec<Range<usize>> = blocks.into_iter().filter(|block| is_supports_header(&masked.code[block.selector.clone()])).map(|block| block.selector).collect();
    merge_sorted_ranges(ranges)
}
