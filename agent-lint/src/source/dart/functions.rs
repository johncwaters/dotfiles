use super::brackets::Brackets;
use super::just_before;
use crate::pattern::Pattern;
use crate::text::floor_boundary;
use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

const LONGEST_HEADER: usize = 2000;
const CONTROL_WORDS: [&str; 8] = ["if", "for", "while", "switch", "catch", "assert", "on", "when"];
const BODY_MARKERS: [&str; 2] = ["async", "sync"];

static CONTROL_BLOCK: Pattern = Pattern::new(r"(?:\b(?:else|try|finally|do)|\bon\s{1,80}[\w.<>]+)$");
static INITIALIZER: Pattern = Pattern::new(r"\)\s{0,80}:\s{0,80}(?:super|this|assert|[_a-z]\w*\s{0,80}=)");
static NAME_BEFORE: Pattern = Pattern::new(r"(?:^|[^\w$.])((?:[\w$]+\.)?[\w$]+)(?:<(?:[^()<>]|<(?:[^()<>]|<[^()<>]*>)*>)*>)?$");
static GETTER_NAME: Pattern = Pattern::new(r"\bget\s{1,80}([\w$]+)$");
static TYPE_NAME: Pattern = Pattern::new(r"^_?[A-Z]");
static OVERRIDDEN_PARAMETERS: Pattern = Pattern::new(r"@override\b[^;{}(]*\(");

struct Header<'code> {
    name: &'code str,
    open_index: usize,
    end: usize,
}

pub struct DartFunction<'code> {
    pub name: &'code str,
    pub open_index: usize,
    pub header_end: usize,
    pub has_dictated_parameters: bool,
    pub is_block: bool,
    pub body: Range<usize>,
    pub parameters: Vec<Range<usize>>,
}

pub struct DartCode<'code> {
    pub code: &'code str,
    pub brackets: Brackets,
    pub functions: Vec<DartFunction<'code>>,
    pub control_blocks: HashSet<usize>,
}

fn without_body_marker(header: &str) -> &str {
    let bare = header.strip_suffix('*').unwrap_or(header);
    let before = bare.trim_end_matches(|letter: char| letter.is_ascii_alphanumeric() || letter == '_');
    if BODY_MARKERS.contains(&&bare[before.len()..]) { before.trim_end() } else { header }
}

fn header_end_of(code: &str, body_index: usize) -> usize {
    let window_start = floor_boundary(code, body_index.saturating_sub(LONGEST_HEADER));
    let window = &code[window_start..body_index];
    let clause_start = window.rfind([';', '{', '}']).map_or(0, |index| index + 1);
    if let Some(initializer) = INITIALIZER.first_in(&window[clause_start..]) {
        return window_start + clause_start + initializer.start + 1;
    }
    window_start + without_body_marker(window.trim_end()).len()
}

fn header_before<'code>(code: &'code str, brackets: &Brackets, body_index: usize) -> Option<Header<'code>> {
    let header_end = header_end_of(code, body_index);
    let close_index = header_end.checked_sub(1)?;
    let open_index = brackets.partner_of(close_index).filter(|_| code.as_bytes()[close_index] == b')');
    let Some(opening) = open_index else {
        let getter = GETTER_NAME.captures_in(just_before(code, header_end)).pop()?;
        return Some(Header { name: getter.group(1), open_index: floor_boundary(code, close_index), end: header_end });
    };
    let named = NAME_BEFORE.captures_in(just_before(code, opening).trim_end()).pop();
    Some(Header { name: named.map_or("", |found| found.group(1)), open_index: opening, end: header_end })
}

fn parameters_between(code: &str, brackets: &Brackets, header: &Header) -> Vec<Range<usize>> {
    let Some(close_index) = brackets.partner_of(header.open_index).filter(|partner| *partner > header.open_index) else {
        return Vec::new();
    };
    let parts = brackets.parts_between(code, header.open_index + 1..close_index);
    let expanded = parts.into_iter().flat_map(|part| {
        let group_index = part.end - code[part.clone()].trim_start().len();
        let group_end = brackets.partner_of(group_index).filter(|_| matches!(code.as_bytes()[group_index], b'{' | b'['));
        group_end.map_or_else(|| vec![part], |end| brackets.parts_between(code, group_index + 1..end))
    });
    expanded.collect()
}

impl<'code> DartCode<'code> {
    pub fn of(code: &'code str) -> Self {
        let mut dart = Self { code, brackets: Brackets::of(code), functions: Vec::new(), control_blocks: HashSet::new() };
        let overridden: HashSet<usize> = dart.overridden_parameters().iter().map(|range| range.start).collect();
        let arrow_body_ends = dart.brackets.arrow_body_ends(code);
        let blocks = code.match_indices('{').map(|(index, _)| (index, true));
        let openers: BTreeMap<usize, bool> = blocks.chain(code.match_indices("=>").map(|(index, _)| (index, false))).collect();
        for (index, is_block) in openers {
            let header = header_before(code, &dart.brackets, index);
            let is_control = header.as_ref().is_some_and(|known| CONTROL_WORDS.contains(&known.name));
            if is_block && (is_control || CONTROL_BLOCK.matches(just_before(code, index).trim_end())) {
                dart.control_blocks.insert(index);
            }
            let body_start = if is_block { index + 1 } else { index + 2 };
            let body_end = if is_block { dart.brackets.partner_of(index) } else { arrow_body_ends.get(&body_start).copied() };
            let (Some(known), Some(end)) = (header.filter(|_| !is_control), body_end) else {
                continue;
            };
            dart.functions.push(DartFunction {
                name: known.name,
                open_index: known.open_index,
                header_end: known.end,
                has_dictated_parameters: TYPE_NAME.matches(known.name) || known.name == "copyWith" || overridden.contains(&known.open_index),
                is_block,
                body: body_start..end,
                parameters: parameters_between(code, &dart.brackets, &known),
            });
        }
        dart
    }

    pub fn overridden_parameters(&self) -> Vec<Range<usize>> {
        let openings = OVERRIDDEN_PARAMETERS.ranges_in(self.code).into_iter().map(|found| found.end - 1);
        openings.map(|open_index| open_index..self.brackets.partner_of(open_index).unwrap_or(self.code.len())).collect()
    }
}
