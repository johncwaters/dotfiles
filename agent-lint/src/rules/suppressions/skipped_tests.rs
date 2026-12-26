use crate::pattern::Pattern;
use crate::text::{ceil_boundary, floor_boundary};

const MAX_TEST_NAME_BYTES: usize = 80;
const MAX_OPTION_BYTES: usize = 200;

static SKIPPED_TEST: Pattern = Pattern::new(concat!(
    r"(?m)(?:^|[^\w$])(?:it|test|describe|context|suite)(?:\.\w+)*\.(?:only|skip|skipIf|todo)\b|(?:^|[^\w$.])(?:x(?:it|test|describe)|f(?:it|describe))\s*\(",
    r"|@pytest\.mark\.(?:skip|skipif|xfail)\b|@unittest\.skip\w*\b",
));
static TEST_OPTION: Pattern = Pattern::new(r"[{,]\s*(?:only|skip|todo)\s*:(?!\s*false\b)");
static LITERAL_SKIP: Pattern = Pattern::new(r"^[{,]\s*(?:only|skip)\s*:\s*true\b");
static TEST_CALL: Pattern = Pattern::new(r"(?:^|[^\w$.])(?:it|test|describe|context|suite|group|testWidgets)(?:\.\w+)*\s*$");

struct OpenBrackets {
    innermost: Option<usize>,
    around_it: Option<usize>,
}

fn open_brackets_at(code: &str, offsets: &[usize]) -> Vec<OpenBrackets> {
    let mut found = Vec::with_capacity(offsets.len());
    let mut open: Vec<usize> = Vec::new();
    let mut waiting = offsets.iter().peekable();
    for (index, byte) in code.bytes().enumerate() {
        match byte {
            b'(' | b'[' | b'{' => open.push(index),
            b')' | b']' | b'}' => drop(open.pop()),
            _ => {}
        }
        if waiting.next_if_eq(&&index).is_some() {
            found.push(OpenBrackets { innermost: open.last().copied(), around_it: open.iter().rev().nth(1).copied() });
        }
    }
    found
}

fn is_in_a_test_call(code: &str, open: &OpenBrackets) -> bool {
    let opens_with = |bracket: Option<usize>, letter: u8| bracket.is_some_and(|index| code.as_bytes()[index] == letter);
    let call = if opens_with(open.innermost, b'{') { open.around_it } else { open.innermost };
    opens_with(call, b'(') && call.is_some_and(|index| TEST_CALL.matches(&code[ceil_boundary(code, index.saturating_sub(MAX_TEST_NAME_BYTES))..index]))
}

fn skipping_options_in(code: &str) -> Vec<usize> {
    let options = TEST_OPTION.ranges_in(code);
    let starts: Vec<usize> = options.iter().map(|option| option.start).collect();
    let is_literal_skip = |start: usize| LITERAL_SKIP.matches(&code[start..floor_boundary(code, start + MAX_OPTION_BYTES)]);
    let judged = options.iter().zip(open_brackets_at(code, &starts));
    judged.filter(|(option, open)| is_literal_skip(option.start) || is_in_a_test_call(code, open)).map(|(option, _)| option.end - 1).collect()
}

pub fn skipped_tests_in(code_and_comments: &str, code: &str) -> Vec<usize> {
    let calls = SKIPPED_TEST.ranges_in(code_and_comments).into_iter().map(|call| call.end - 1);
    calls.chain(skipping_options_in(code)).collect()
}
