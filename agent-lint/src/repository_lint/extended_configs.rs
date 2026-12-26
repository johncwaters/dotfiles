use super::checkout::without_dots;
use crate::language::file_name_of;
use crate::linters::owners::is_a_linter_config;
use std::collections::HashSet;
use std::path::Path;

const EXTENDING_KEYS: [&str; 2] = ["extends", "extend"];
const QUOTES: [char; 2] = ['"', '\''];

fn value_after_a_key(text_from_key: &str) -> Option<&str> {
    let after_key = EXTENDING_KEYS.iter().find_map(|key| text_from_key.strip_prefix(key))?;
    let value = after_key.trim_start_matches(QUOTES).trim_start().strip_prefix([':', '='])?.trim_start();
    let closing = if value.starts_with('[') { ']' } else { '\n' };
    value.split(closing).next()
}

fn extended_in(config: &str) -> Vec<&str> {
    let values = config.match_indices(EXTENDING_KEYS[1]).filter_map(|(start, _)| value_after_a_key(&config[start..]));
    values.flat_map(|value| value.split(QUOTES).skip(1).step_by(2)).collect()
}

pub fn configs_and_what_they_extend(checkout: &Path, file_paths: Vec<String>) -> HashSet<String> {
    let mut waiting: Vec<String> = file_paths.into_iter().filter(|file_path| is_a_linter_config(file_name_of(file_path))).collect();
    let mut known: HashSet<String> = waiting.iter().cloned().collect();
    while let Some(config_path) = waiting.pop() {
        let config = std::fs::read_to_string(checkout.join(&config_path)).unwrap_or_default();
        let folder = Path::new(&config_path).parent().unwrap_or(Path::new(""));
        for named in extended_in(&config) {
            let extended = without_dots(&folder.join(named)).to_string_lossy().into_owned();
            if checkout.join(&extended).is_file() && known.insert(extended.clone()) {
                waiting.push(extended);
            }
        }
    }
    known
}
