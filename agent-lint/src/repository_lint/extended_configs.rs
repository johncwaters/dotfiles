use super::checkout::without_dots;
use crate::judge::MAX_JUDGED_BYTES;
use crate::language::{extension_of, file_name_of};
use crate::linters::owners::{extended_biome_values, is_a_linter_config, parse_jsonc, quoted_end};
use crate::text::{is_word_byte, plain_text, read_regular_file};
use std::collections::HashSet;
use std::path::Path;

fn triple_quoted_end(bytes: &[u8], start: usize, quote: u8) -> usize {
    let closing = [quote; 3];
    let mut index = start + 3;
    while index < bytes.len() {
        if quote == b'"' && bytes[index] == b'\\' {
            index = (index + 2).min(bytes.len());
            continue;
        }
        if bytes[index..].starts_with(&closing) {
            return index + 3;
        }
        index += 1;
    }
    bytes.len()
}

fn without_toml_comments(text: &str) -> String {
    let normalized = plain_text(text);
    let bytes = normalized.as_bytes();
    let mut cleaned = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'"' || byte == b'\'' {
            let end = if bytes[index..].starts_with(&[byte; 3]) { triple_quoted_end(bytes, index, byte) } else { quoted_end(bytes, index, byte) };
            cleaned.extend_from_slice(&bytes[index..end]);
            index = end;
            continue;
        }
        if byte == b'#' {
            index = bytes[index..].iter().position(|entry| *entry == b'\n').map_or(bytes.len(), |offset| index + offset);
            continue;
        }
        cleaned.push(byte);
        index += 1;
    }
    String::from_utf8(cleaned).unwrap_or_default()
}

fn unescape_toml_basic(raw: &str) -> Option<String> {
    let json_literal = format!("\"{}\"", raw.replace('\n', "\\n"));
    serde_json::from_str::<String>(&json_literal).ok()
}

fn parse_toml_string(value: &str) -> Option<String> {
    let trimmed = value.trim_start();
    let bytes = trimmed.as_bytes();
    if bytes.starts_with(b"\"\"\"") {
        let end = triple_quoted_end(bytes, 0, b'"');
        let inner = trimmed.get(3..end.checked_sub(3)?)?;
        return unescape_toml_basic(inner.strip_prefix('\n').unwrap_or(inner));
    }
    if bytes.starts_with(b"'''") {
        let end = triple_quoted_end(bytes, 0, b'\'');
        let inner = trimmed.get(3..end.checked_sub(3)?)?;
        return Some(inner.strip_prefix('\n').unwrap_or(inner).to_owned());
    }
    if bytes.starts_with(b"\"") {
        let end = quoted_end(bytes, 0, b'"');
        return unescape_toml_basic(trimmed.get(1..end.checked_sub(1)?)?);
    }
    if bytes.starts_with(b"'") {
        let end = quoted_end(bytes, 0, b'\'');
        return Some(trimmed.get(1..end.checked_sub(1)?)?.to_owned());
    }
    None
}

fn toml_extended_in(config: &str) -> Vec<String> {
    let cleaned = without_toml_comments(config);
    let mut found = Vec::new();
    for (start, _) in cleaned.match_indices("extend") {
        if start > 0 && is_word_byte(cleaned.as_bytes()[start - 1]) {
            continue;
        }
        let after = cleaned[start + "extend".len()..].trim_start();
        let Some(value) = after.strip_prefix('=') else {
            continue;
        };
        if let Some(parsed) = parse_toml_string(value) {
            found.push(parsed);
        }
    }
    found
}

fn extended_in_file(checkout: &Path, config_path: &str) -> Vec<String> {
    let full = checkout.join(config_path);
    if extension_of(config_path).as_deref() == Some("toml") {
        return read_regular_file(&full, MAX_JUDGED_BYTES).map_or_else(Vec::new, |text| toml_extended_in(&text));
    }
    parse_jsonc(&full).map_or_else(Vec::new, |config| extended_biome_values(&config))
}

pub fn configs_and_what_they_extend(checkout: &Path, file_paths: Vec<String>) -> HashSet<String> {
    let canonical_checkout = checkout.canonicalize().ok();
    let mut waiting: Vec<String> = file_paths.into_iter().filter(|file_path| is_a_linter_config(file_name_of(file_path))).collect();
    let mut known: HashSet<String> = waiting.iter().cloned().collect();
    while let Some(config_path) = waiting.pop() {
        let folder = Path::new(&config_path).parent().unwrap_or(Path::new(""));
        for named in extended_in_file(checkout, &config_path).into_iter().filter(|named| !Path::new(named).is_absolute()) {
            let extended = without_dots(&folder.join(named)).to_string_lossy().into_owned();
            let full = checkout.join(&extended);
            let is_inside = canonical_checkout.as_ref().is_some_and(|root| full.canonicalize().is_ok_and(|canonical| canonical.starts_with(root)));
            if is_inside && full.is_file() && known.insert(extended.clone()) {
                waiting.push(extended);
            }
        }
    }
    known
}
