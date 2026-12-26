use super::Linter;
use super::workspace::Side;
use serde_json::Value;
use std::collections::HashSet;

const RUFF_SYNTAX_CODE: &str = "invalid-syntax";
const SHELL_CODES_OF_UNREAD_FILES: [u64; 6] = [1070, 1071, 1072, 1073, 1088, 1089];

pub struct Finding {
    pub side: Side,
    pub file_index: usize,
    pub line: usize,
    pub code: String,
    pub message: String,
}

pub struct Reading {
    pub linter: Linter,
    pub findings: Vec<Finding>,
    unread_files: HashSet<(Side, usize)>,
}

struct Row<'output> {
    linted_path: &'output Value,
    line: &'output Value,
    code: Option<String>,
    message: &'output Value,
}

fn oxlint_row(diagnostic: &Value) -> Row<'_> {
    Row { linted_path: &diagnostic["filename"], line: &diagnostic["labels"][0]["span"]["line"], code: diagnostic["code"].as_str().map(str::to_owned), message: &diagnostic["message"] }
}

fn ruff_row(diagnostic: &Value) -> Row<'_> {
    let code = diagnostic["code"].as_str().filter(|code| *code != RUFF_SYNTAX_CODE).map(str::to_owned);
    Row { linted_path: &diagnostic["filename"], line: &diagnostic["location"]["row"], code, message: &diagnostic["message"] }
}

fn python_scope_row(row: &Value) -> Row<'_> {
    Row { linted_path: &row["path"], line: &row["line"], code: row["rule"].as_str().map(str::to_owned), message: &row["message"] }
}

fn shellcheck_row(comment: &Value) -> Row<'_> {
    let code = comment["code"].as_u64().filter(|number| !SHELL_CODES_OF_UNREAD_FILES.contains(number)).map(|number| format!("SC{number}"));
    Row { linted_path: &comment["file"], line: &comment["line"], code, message: &comment["message"] }
}

fn rows_of(linter: Linter, output: &Value) -> Option<Vec<Row<'_>>> {
    let (rows, row_of): (&Value, fn(&Value) -> Row) = match linter {
        Linter::Oxlint => (&output["diagnostics"], oxlint_row),
        Linter::Ruff => (output, ruff_row),
        Linter::PythonScopes => (output, python_scope_row),
        Linter::ShellCheck => (&output["comments"], shellcheck_row),
    };
    Some(rows.as_array()?.iter().map(row_of).collect())
}

fn line_number(line: &Value) -> usize {
    line.as_u64().and_then(|number| usize::try_from(number).ok()).unwrap_or(1)
}

impl Reading {
    pub fn of(linter: Linter, output_text: &str) -> Option<Self> {
        let output: Value = serde_json::from_str(output_text).ok()?;
        let mut reading = Self { linter, findings: Vec::new(), unread_files: HashSet::new() };
        for row in rows_of(linter, &output)? {
            let Some((side, file_index)) = row.linted_path.as_str().and_then(Side::of_linted_path) else {
                continue;
            };
            let Some(code) = row.code else {
                reading.unread_files.insert((side, file_index));
                continue;
            };
            let message = row.message.as_str().unwrap_or_default().lines().next().unwrap_or_default().to_owned();
            reading.findings.push(Finding { side, file_index, line: line_number(row.line), code, message });
        }
        Some(reading)
    }

    pub fn has_read(&self, file_index: usize) -> bool {
        Side::BOTH.into_iter().all(|side| !self.unread_files.contains(&(side, file_index)))
    }
}
