use super::calls::{arguments_at, text_after};
use super::syntax::{Header, TimerSyntax};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;

const MAX_CONDITION_BYTES: usize = 400;
const MAX_OPENING_BYTES: usize = 80;

static CLOCK: Pattern = Pattern::new(concat!(
    r"\b(?:Date|performance|DateTime|Instant|SystemTime|Clock)(?:\.|::)now\(|\bnew\s+Date\(\s*\)|\bprocess\.hrtime\b|\b(?:time|loop)\.time(?:_ns)?\(",
    r"|\b(?:monotonic|perf_counter)(?:_ns)?\(|\b(?:datetime|timezone)\.(?:now|utcnow)\(|\btime\.(?:Now|Since|Until)\(|\.elapsed(?:\(|Milliseconds|Microseconds)",
    r#"|\b(?:EPOCH)?SECONDS\b|\bdate\s+(?:-u\s+)?["'_]?\+"#,
));
static PARENTHESIS: Pattern = Pattern::new(r"^\s*(?:await\s*)?\(");
static SHELL_BODY: Pattern = Pattern::new(r"[;\n]\s*do\b");
static ITERATION: Pattern = Pattern::new(r"\b(?:in|of|range)\b|:");

fn parenthesised_header(code: &str, start: usize) -> Option<&str> {
    let opening = PARENTHESIS.first_in(text_after(code, start, MAX_OPENING_BYTES))?;
    let header_start = start + opening.end;
    arguments_at(code, header_start).map(|arguments| &code[header_start..arguments.end - 1])
}

fn header_until(code: &str, start: usize, terminator: char) -> Option<&str> {
    let header = text_after(code, start, MAX_CONDITION_BYTES);
    let mut depth = 0_i32;
    for (index, letter) in header.char_indices() {
        if depth == 0 && letter == terminator {
            return Some(&header[..index]);
        }
        depth += i32::from("([{".contains(letter)) - i32::from(")]}".contains(letter));
    }
    None
}

fn header_at(code: &str, start: usize, header: Header) -> Option<&str> {
    match header {
        Header::Parenthesised => parenthesised_header(code, start),
        Header::Until(terminator) => header_until(code, start, terminator),
        Header::ShellCommand => {
            let command = text_after(code, start, MAX_CONDITION_BYTES);
            SHELL_BODY.first_in(command).map(|body| &command[..body.start])
        }
    }
}

fn reads_the_clock(keyword: &str, header: &str) -> bool {
    let bounding_part = header.split(';').nth(1);
    if keyword != "for" {
        return CLOCK.matches(header);
    }
    bounding_part.map_or_else(|| !ITERATION.matches(header) && CLOCK.matches(header), |condition| CLOCK.matches(condition))
}

pub fn clock_loops_in(masked: &MaskedText, syntax: &TimerSyntax) -> Vec<usize> {
    let Some((pattern, header)) = &syntax.loops else {
        return Vec::new();
    };
    let read_text = if masked.language.is_shell() { masked.text } else { masked.code.as_str() };
    let loops = pattern.ranges_in(&masked.code).into_iter();
    loops.filter(|keyword| header_at(read_text, keyword.end, *header).is_some_and(|written| reads_the_clock(&masked.code[keyword.clone()], written))).map(|keyword| keyword.start).collect()
}
