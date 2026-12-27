use super::markup::merge_sorted_ranges;
use crate::language::Language;
use crate::source::masked::MaskedText;
use std::ops::Range;

pub(super) struct CssBlock {
    pub selector: Range<usize>,
    pub body: Range<usize>,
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

pub(super) fn css_blocks_in(code: &str) -> Vec<CssBlock> {
    let bytes = code.as_bytes();
    let mut blocks = Vec::new();
    let mut open_stack: Vec<(Range<usize>, usize)> = Vec::new();
    let mut header_start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if is_url_call_at(bytes, index) {
            index = skip_url_token(bytes, index);
            continue;
        }
        match bytes[index] {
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
        index += 1;
    }
    blocks
}

fn contains_font_face(text: &str) -> bool {
    text.as_bytes().windows(10).any(|window| window.eq_ignore_ascii_case(b"@font-face"))
}

fn subtract_nested(base: Range<usize>, nested_blocks: &[CssBlock], code_len: usize, out: &mut Vec<Range<usize>>) {
    let first = nested_blocks.partition_point(|block| block.body.start < base.start);
    let mut cuts = Vec::new();
    for child in &nested_blocks[first..] {
        if child.body.start >= base.end {
            break;
        }
        if child.body.end <= base.end {
            cuts.push(child.selector.start.max(base.start)..(child.body.end + 1).min(code_len).min(base.end));
        }
    }
    let merged_cuts = merge_sorted_ranges(cuts);
    let mut cursor = base.start;
    for cut in merged_cuts {
        if cut.start > cursor {
            out.push(cursor..cut.start);
        }
        cursor = cursor.max(cut.end);
    }
    if cursor < base.end {
        out.push(cursor..base.end);
    }
}

pub(super) fn font_face_ranges(masked: &MaskedText) -> Vec<Range<usize>> {
    if !matches!(masked.language, Language::Css | Language::NestedCss) || !contains_font_face(&masked.code) {
        return Vec::new();
    }
    let blocks = css_blocks_in(&masked.code);
    let mut font_faces = Vec::new();
    let mut other_blocks = Vec::new();
    for block in blocks {
        if masked.code[block.selector.clone()].trim().eq_ignore_ascii_case("@font-face") {
            font_faces.push(block.body);
            continue;
        }
        other_blocks.push(block);
    }
    if font_faces.is_empty() {
        return Vec::new();
    }
    other_blocks.sort_unstable_by_key(|block| block.body.start);
    let mut allowed = Vec::with_capacity(font_faces.len());
    for body in font_faces {
        subtract_nested(body, &other_blocks, masked.code.len(), &mut allowed);
    }
    merge_sorted_ranges(allowed)
}
