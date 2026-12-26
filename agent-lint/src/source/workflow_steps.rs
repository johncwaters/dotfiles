use super::embedded::block_scalar_parent_width;
use crate::pattern::Pattern;

const MAX_BLANK_LINES_BEFORE_VALUE: usize = 20;

static RUN_KEY: Pattern = Pattern::new(r#"^( *(?:- +)*)(?:run|"run"|'run') *:(?:[ \t]+|$)(?:[&!]\S*(?:[ \t]+|$))*"#);
static FLOW_MAPPING: Pattern = Pattern::new(r"^ *(?:- +)*(?:[\w-]+ *: +)?\{");
static FLOW_RUN: Pattern = Pattern::new(r#"[{,] *(?:run|"run"|'run') *: +("(?:\\.|[^"\\])*"|'(?:''|[^'])*'|[^,}]*)"#);
static DOUBLE_QUOTED: Pattern = Pattern::new(r#"^"((?:\\[\s\S]|[^"\\])*)""#);
static SINGLE_QUOTED: Pattern = Pattern::new(r"^'((?:''|[^'])*)'");
static NESTED_NODE: Pattern = Pattern::new(r#"^\s*(?:- |[\w."'-]+ *:(?:\s|$))"#);
static TRAILING_COMMENT: Pattern = Pattern::new(r"(?:^|\s)#[\s\S]*$");

struct Step {
    command: String,
    line_count: usize,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn indented_below<'lines, 'text>(lines: &'lines [&'text str], key_column: usize) -> &'lines [&'text str] {
    let line_count = lines.iter().position(|line| !line.trim().is_empty() && indent_of(line) <= key_column).unwrap_or(lines.len());
    &lines[..line_count]
}

fn folded(lines: &[&str]) -> String {
    let base_indent = lines.iter().find(|line| !line.trim().is_empty()).map_or(0, |line| indent_of(line));
    let mut text = String::new();
    for line in lines {
        match (line.trim(), indent_of(line) > base_indent) {
            ("", _) => text.push('\n'),
            (_, true) => text.extend(["\n", line, "\n"]),
            (words, false) => text.extend([words, " "]),
        }
    }
    text
}

fn unescaped(quoted: &str) -> String {
    let mut text = String::new();
    let mut letters = quoted.chars();
    while let Some(letter) = letters.next() {
        let escaped = if letter == '\\' { letters.next() } else { None };
        text.push(match escaped {
            Some('n') => '\n',
            Some('t') => '\t',
            other => other.unwrap_or(letter),
        });
    }
    text
}

fn decoded(scalar: &str) -> String {
    if let Some(quoted) = DOUBLE_QUOTED.captures_in(scalar).first() {
        return unescaped(quoted.group(1));
    }
    if let Some(quoted) = SINGLE_QUOTED.captures_in(scalar).first() {
        return quoted.group(1).replace("''", "'");
    }
    TRAILING_COMMENT.removed_from(scalar).into_owned()
}

fn flow_step(line: &str) -> Option<Step> {
    let written = if FLOW_MAPPING.matches(line) { FLOW_RUN.captures_in(line) } else { Vec::new() };
    written.first().map(|value| Step { command: decoded(value.group(1)), line_count: 1 })
}

fn is_nested_node(lines_below: &[&str]) -> bool {
    let first_written = lines_below.iter().take(MAX_BLANK_LINES_BEFORE_VALUE).find(|line| !line.trim().is_empty());
    first_written.is_none_or(|line| NESTED_NODE.matches(line))
}

fn step_at(lines: &[&str]) -> Option<Step> {
    let (line, lines_below) = lines.split_first()?;
    let keys = RUN_KEY.captures_in(line);
    let Some(key) = keys.first() else {
        return flow_step(line);
    };
    let value = line[key.range.end..].trim();
    let has_no_inline_value = value.is_empty() || value.starts_with('#');
    if has_no_inline_value && is_nested_node(lines_below) {
        return None;
    }
    let below = indented_below(lines_below, key.group(1).len());
    let line_count = below.len() + 1;
    if value.starts_with('|') {
        return Some(Step { command: below.join("\n"), line_count });
    }
    if value.starts_with('>') {
        return Some(Step { command: folded(below), line_count });
    }
    let inline_value = if has_no_inline_value { "" } else { value };
    let wrapped_lines: Vec<&str> = std::iter::once(inline_value).chain(below.iter().map(|wrapped| wrapped.trim())).collect();
    Some(Step { command: decoded(folded(&wrapped_lines).trim()), line_count })
}

fn block_scalar_line_count(lines: &[&str]) -> usize {
    let (header, below) = (lines[0], &lines[1..]);
    block_scalar_parent_width(header.trim_end()).map_or(0, |parent_width| below.iter().take_while(|line| line.trim().is_empty() || indent_of(line) >= parent_width).count())
}

pub fn commands_in(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut commands = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let step = step_at(&lines[index..]);
        index += step.as_ref().map_or_else(|| 1 + block_scalar_line_count(&lines[index..]), |known| known.line_count);
        commands.extend(step.map(|known| known.command));
    }
    commands
}
