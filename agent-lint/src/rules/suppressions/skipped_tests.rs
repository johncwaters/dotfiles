use crate::pattern::Pattern;
use crate::text::ceil_boundary;
use std::collections::{HashMap, HashSet};

const MAX_TEST_NAME_BYTES: usize = 80;
const MAX_PREFIX_SCAN_BYTES: usize = 200;

static SKIPPED_TEST: Pattern = Pattern::new(concat!(
    r"(?m)(?:^|[^\w$])(?:it|test|describe|context|suite)(?:\.\w+)*\.(?:only|skip|skipIf|todo)\b|(?:^|[^\w$.])(?:x(?:it|test|describe)|f(?:it|describe))\s*\(",
    r"|@pytest\.mark\.(?:skip|skipif|xfail)\b|@unittest\.skip\w*\b",
));
static TEST_OPTION: Pattern = Pattern::new(r"[{,]\s*(?:only|skip|todo)\s*:(?!\s*false\b)");
static TEST_CALL: Pattern = Pattern::new(r"(?:^|[^\w$.])(?:it|test|describe|context|suite|group|testWidgets)(?:\.\w+)*\s*$");
static ASSIGNED_OBJECT: Pattern = Pattern::new(r"\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)(?:\s*:\s*[^=\n]{1,80})?\s*=\s*\(?$");
static IDENT_WORD: Pattern = Pattern::new(r"\b[A-Za-z_$][\w$]*\b");

struct BracketMap {
    enclosing: Vec<Vec<usize>>,
    matching_open: HashMap<usize, usize>,
    call_ranges: Vec<(usize, usize)>,
}

fn close_bracket(byte: u8, index: usize, open: &mut Vec<usize>, matching_open: &mut HashMap<usize, usize>, call_ranges: &mut Vec<(usize, usize)>) {
    let Some(start) = open.pop() else {
        return;
    };
    matching_open.insert(index, start);
    if byte == b')' {
        call_ranges.push((start, index));
    }
}

fn scan_brackets(code: &str, offsets: &[usize]) -> BracketMap {
    let mut enclosing = Vec::with_capacity(offsets.len());
    let mut matching_open = HashMap::new();
    let mut call_ranges = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut waiting = offsets.iter().peekable();
    for (index, &byte) in code.as_bytes().iter().enumerate() {
        match byte {
            b'(' | b'[' | b'{' => open.push(index),
            b')' | b']' | b'}' => close_bracket(byte, index, &mut open, &mut matching_open, &mut call_ranges),
            _ => {}
        }
        if waiting.next_if_eq(&&index).is_some() {
            let tail_start = open.len().saturating_sub(6);
            enclosing.push(open[tail_start..].to_vec());
        }
    }
    BracketMap { enclosing, matching_open, call_ranges }
}

fn strip_generic_prefix(code: &str, mut end: usize) -> usize {
    let bytes = code.as_bytes();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end == 0 || bytes[end - 1] != b'>' {
        return end;
    }
    let floor = end.saturating_sub(MAX_PREFIX_SCAN_BYTES);
    let mut depth = 0_usize;
    let mut cursor = end;
    while cursor > floor {
        cursor -= 1;
        match bytes[cursor] {
            b'>' => depth += 1,
            b'<' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return cursor;
                }
            }
            _ => {}
        }
    }
    end
}

fn is_test_call_open(code: &str, call_open: usize, matching_open: &HashMap<usize, usize>) -> bool {
    let mut cursor = strip_generic_prefix(code, call_open);
    let bytes = code.as_bytes();
    while cursor > 0 && bytes[cursor - 1].is_ascii_whitespace() {
        cursor -= 1;
    }
    if cursor > 0 && bytes[cursor - 1] == b')' {
        let Some(&earlier_open) = matching_open.get(&(cursor - 1)) else {
            return false;
        };
        cursor = strip_generic_prefix(code, earlier_open);
    }
    let start = ceil_boundary(code, cursor.saturating_sub(MAX_TEST_NAME_BYTES));
    TEST_CALL.matches(&code[start..cursor])
}

fn is_in_a_test_call(code: &str, stack: &[usize], matching_open: &HashMap<usize, usize>) -> bool {
    let bytes = code.as_bytes();
    let Some(mut position) = stack.len().checked_sub(1) else {
        return false;
    };
    if bytes[stack[position]] == b'{' {
        let Some(earlier) = position.checked_sub(1) else {
            return false;
        };
        position = earlier;
    }
    while bytes[stack[position]] == b'(' {
        if is_test_call_open(code, stack[position], matching_open) {
            return true;
        }
        let Some(earlier) = position.checked_sub(1) else {
            return false;
        };
        position = earlier;
    }
    false
}

fn record_top_level_words<'source>(code: &'source str, open: usize, close: usize, passed: &mut HashSet<&'source str>) {
    let bytes = code.as_bytes();
    let mut depth = 0_usize;
    let mut slice_start = open + 1;
    for cursor in (open + 1)..close {
        let byte = bytes[cursor];
        if matches!(byte, b'(' | b'[' | b'{') {
            if depth == 0 {
                passed.extend(IDENT_WORD.ranges_in(&code[slice_start..cursor]).into_iter().map(|found| &code[slice_start + found.start..slice_start + found.end]));
            }
            depth += 1;
        }
        if matches!(byte, b')' | b']' | b'}') {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                slice_start = cursor + 1;
            }
        }
    }
    if depth == 0 && slice_start < close {
        passed.extend(IDENT_WORD.ranges_in(&code[slice_start..close]).into_iter().map(|found| &code[slice_start + found.start..slice_start + found.end]));
    }
}

fn direct_args_of_test_calls<'source>(code: &'source str, brackets: &BracketMap) -> HashSet<&'source str> {
    let mut passed = HashSet::new();
    for &(open, close) in &brackets.call_ranges {
        if is_test_call_open(code, open, &brackets.matching_open) {
            record_top_level_words(code, open, close, &mut passed);
        }
    }
    passed
}

fn binding_name_before_brace<'source>(code: &'source str, stack: &[usize]) -> Option<&'source str> {
    let &brace = stack.last()?;
    if code.as_bytes()[brace] != b'{' {
        return None;
    }
    let start = ceil_boundary(code, brace.saturating_sub(MAX_PREFIX_SCAN_BYTES));
    ASSIGNED_OBJECT.captures_in(&code[start..brace]).into_iter().next().map(|found| found.group(1))
}

fn skipping_options_in(code: &str) -> Vec<usize> {
    let options = TEST_OPTION.ranges_in(code);
    if options.is_empty() {
        return Vec::new();
    }
    let starts: Vec<usize> = options.iter().map(|option| option.start).collect();
    let brackets = scan_brackets(code, &starts);
    let mut test_call_args: Option<HashSet<&str>> = None;
    let mut offsets = Vec::new();
    for (option, stack) in options.iter().zip(&brackets.enclosing) {
        if is_in_a_test_call(code, stack, &brackets.matching_open) {
            offsets.push(option.end - 1);
            continue;
        }
        if let Some(binding_name) = binding_name_before_brace(code, stack) {
            let args = test_call_args.get_or_insert_with(|| direct_args_of_test_calls(code, &brackets));
            if args.contains(binding_name) {
                offsets.push(option.end - 1);
            }
        }
    }
    offsets
}

pub fn skipped_tests_in(code_and_comments: &str, code: &str) -> Vec<usize> {
    let calls = SKIPPED_TEST.ranges_in(code_and_comments).into_iter().map(|call| call.end - 1);
    calls.chain(skipping_options_in(code)).collect()
}
