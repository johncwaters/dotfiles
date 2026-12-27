use super::Linter;
use super::workspace::Side;
use serde_json::Value;
use std::collections::HashSet;

pub const UNPARSED_CODE: &str = "invalid-syntax";
pub const UNSUPPORTED_SHELL_CODE: &str = "unsupported-shell";
pub const REJECTED_TYPE_CONFIG_CODE: &str = "typescript(tsconfig-error)";
const SHELL_CODES_OF_UNPARSED_FILES: [u64; 5] = [1070, 1072, 1073, 1088, 1089];
const SHELL_CODE_OF_AN_UNSUPPORTED_SHELL: u64 = 1071;

pub struct Finding {
    pub side: Side,
    pub file_index: usize,
    pub line: usize,
    pub offset: Option<usize>,
    pub outer_offset: Option<usize>,
    pub code: String,
    pub message: String,
}

pub struct Reading {
    pub linter: Linter,
    pub findings: Vec<Finding>,
    unread_files: HashSet<(Side, usize)>,
}

pub struct Row {
    pub path: String,
    pub line: usize,
    pub offset: Option<usize>,
    pub outer_offset: Option<usize>,
    pub code: String,
    pub message: String,
}

fn text_at(holder: &Value, pointer: &str) -> String {
    holder.pointer(pointer).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn code_at(holder: &Value, pointer: &str) -> String {
    holder.pointer(pointer).and_then(Value::as_str).unwrap_or(UNPARSED_CODE).to_owned()
}

fn line_at(holder: &Value, pointer: &str) -> usize {
    holder.pointer(pointer).and_then(Value::as_u64).and_then(|number| usize::try_from(number).ok()).unwrap_or(1)
}

fn optional_usize_at(holder: &Value, pointer: &str) -> Option<usize> {
    holder.pointer(pointer).and_then(Value::as_u64).and_then(|number| usize::try_from(number).ok())
}

fn oxlint_row(diagnostic: &Value) -> Row {
    let code = code_at(diagnostic, "/code");
    let message = text_at(diagnostic, "/message");
    let explained = if code == REJECTED_TYPE_CONFIG_CODE { format!("{message}: {}", text_at(diagnostic, "/help")) } else { message };
    Row {
        path: text_at(diagnostic, "/filename"),
        line: line_at(diagnostic, "/labels/0/span/line"),
        offset: optional_usize_at(diagnostic, "/labels/0/span/offset"),
        outer_offset: optional_usize_at(diagnostic, "/labels/1/span/offset"),
        code,
        message: explained,
    }
}

fn ruff_row(diagnostic: &Value) -> Row {
    Row {
        path: text_at(diagnostic, "/filename"),
        line: line_at(diagnostic, "/location/row"),
        offset: None,
        outer_offset: None,
        code: code_at(diagnostic, "/code"),
        message: text_at(diagnostic, "/message"),
    }
}

fn python_scope_row(row: &Value) -> Row {
    let unread = text_at(row, "/unread");
    let message = if unread.is_empty() { text_at(row, "/message") } else { unread };
    Row { path: text_at(row, "/path"), line: line_at(row, "/line"), offset: None, outer_offset: None, code: code_at(row, "/rule"), message }
}

fn shellcheck_row(comment: &Value) -> Row {
    let code = match comment["code"].as_u64().unwrap_or_default() {
        SHELL_CODE_OF_AN_UNSUPPORTED_SHELL => UNSUPPORTED_SHELL_CODE.to_owned(),
        unparsed if SHELL_CODES_OF_UNPARSED_FILES.contains(&unparsed) => UNPARSED_CODE.to_owned(),
        number => format!("SC{number}"),
    };
    Row { path: text_at(comment, "/file"), line: line_at(comment, "/line"), offset: None, outer_offset: None, code, message: text_at(comment, "/message") }
}

fn biome_row(diagnostic: &Value) -> Row {
    Row {
        path: text_at(diagnostic, "/location/path"),
        line: line_at(diagnostic, "/location/start/line"),
        offset: None,
        outer_offset: None,
        code: text_at(diagnostic, "/category"),
        message: text_at(diagnostic, "/message"),
    }
}

fn is_a_biome_lint(diagnostic: &Value) -> bool {
    text_at(diagnostic, "/category").starts_with("lint/") && text_at(diagnostic, "/severity") != "info"
}

fn ty_row(diagnostic: &Value) -> Row {
    let check_name = text_at(diagnostic, "/check_name");
    let message = text_at(diagnostic, "/description").replacen(&format!("{check_name}: "), "", 1);
    Row { path: text_at(diagnostic, "/location/path"), line: line_at(diagnostic, "/location/positions/begin/line"), offset: None, outer_offset: None, code: format!("ty({check_name})"), message }
}

pub fn rows_of(linter: Linter, output_text: &str) -> Option<Vec<Row>> {
    let output: Value = serde_json::from_str(output_text).ok()?;
    let (list, row_of): (&Value, fn(&Value) -> Row) = match linter {
        Linter::Oxlint => (&output["diagnostics"], oxlint_row),
        Linter::Biome => (&output["diagnostics"], biome_row),
        Linter::Ruff | Linter::RepositoryRuff => (&output, ruff_row),
        Linter::PythonScopes => (&output, python_scope_row),
        Linter::ShellCheck => (&output["comments"], shellcheck_row),
        Linter::Ty => (&output, ty_row),
        Linter::Clippy | Linter::ImportCircles => return None,
    };
    let is_judged = |diagnostic: &&Value| linter != Linter::Biome || is_a_biome_lint(diagnostic);
    let mut rows: Vec<Row> = list.as_array()?.iter().filter(is_judged).map(row_of).collect();
    for row in &mut rows {
        row.message.truncate(row.message.find('\n').unwrap_or(row.message.len()));
    }
    Some(rows)
}

impl Reading {
    pub fn of(linter: Linter, output_text: &str) -> Option<Self> {
        let mut reading = Self { linter, findings: Vec::new(), unread_files: HashSet::new() };
        for Row { path, line, offset, outer_offset, code, message } in rows_of(linter, output_text)? {
            let Some((side, file_index)) = Side::of_linted_path(&path) else {
                continue;
            };
            if [UNPARSED_CODE, UNSUPPORTED_SHELL_CODE].contains(&code.as_str()) {
                reading.unread_files.insert((side, file_index));
                continue;
            }
            reading.findings.push(Finding { side, file_index, line, offset, outer_offset, code, message });
        }
        Some(reading)
    }

    pub fn has_read(&self, file_index: usize) -> bool {
        Side::BOTH.into_iter().all(|side| !self.unread_files.contains(&(side, file_index)))
    }
}
