use serde_json::Value;

const NOTEBOOK_LANGUAGE_POINTERS: [&str; 2] = ["/metadata/language_info/name", "/metadata/kernelspec/language"];
const PYTHON_CELL_MAGICS: [&str; 4] = ["%%time", "%%timeit", "%%capture", "%%prun"];
const NUMBERS_ONLY_PYTHON_WRITES: [&str; 3] = ["-Infinity", "Infinity", "NaN"];

fn source_of(cell: &Value) -> Option<String> {
    if cell.get("cell_type")?.as_str()? != "code" {
        return None;
    }
    match cell.get("source")? {
        Value::String(source) => Some(source.clone()),
        Value::Array(lines) => Some(lines.iter().filter_map(Value::as_str).collect()),
        _ => None,
    }
}

fn is_python(source: &str) -> bool {
    let first_word = source.split_whitespace().next().unwrap_or_default();
    !first_word.starts_with("%%") || PYTHON_CELL_MAGICS.contains(&first_word)
}

fn without_magics(source: &str) -> String {
    let readable = source.lines().map(|line| if line.trim_start().starts_with(['%', '!']) { "" } else { line });
    readable.collect::<Vec<_>>().join("\n")
}

fn with_plain_numbers(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let (mut is_in_string, mut is_escaped, mut skipped_until) = (false, false, 0);
    for (offset, letter) in text.char_indices() {
        if offset < skipped_until {
            continue;
        }
        let number_here = NUMBERS_ONLY_PYTHON_WRITES.iter().find(|number| !is_in_string && text[offset..].starts_with(*number));
        if let Some(number) = number_here {
            plain.push_str("null");
            skipped_until = offset + number.len();
            continue;
        }
        is_in_string = if letter == '"' && !is_escaped { !is_in_string } else { is_in_string };
        is_escaped = letter == '\\' && !is_escaped;
        plain.push(letter);
    }
    plain
}

pub fn code_in(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some(String::new());
    }
    let notebook: Value = serde_json::from_str(text).or_else(|_| serde_json::from_str(&with_plain_numbers(text))).ok()?;
    let mut languages = NOTEBOOK_LANGUAGE_POINTERS.iter().filter_map(|pointer| notebook.pointer(pointer)?.as_str());
    let cells = notebook.get("cells").and_then(Value::as_array).filter(|_| languages.all(|language| language == "python"));
    Some(cells.into_iter().flatten().filter_map(source_of).filter(|source| is_python(source)).map(|source| without_magics(&source)).collect::<Vec<_>>().join("\n"))
}
