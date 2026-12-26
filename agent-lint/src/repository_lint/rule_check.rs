use super::checkout::WorkFolder;
use super::engine::Bench;
use super::{Pace, Request, judge};
use crate::linters::rule_data::RuleData;
use std::path::Path;
use std::time::Duration;

const LINTER_DEADLINE: Duration = Duration::from_mins(1);
const CLEAN_FILES: [(&str, &str); 2] = [("sample.ts", "export const one = 1;\n"), ("sample.py", "ONE = 1\n")];

pub fn rules_that_do_not_run(rule_folder: &Path) -> Result<Vec<String>, String> {
    let rule_data = RuleData::read_from(rule_folder)?;
    let work = WorkFolder::create()?;
    let folder = |name: &str| std::fs::create_dir(work.path.join(name)).map(|()| work.path.join(name)).map_err(|failure| failure.to_string());
    let root = work.isolated_slot("root")?;
    std::fs::create_dir(&root).map_err(|failure| failure.to_string())?;
    let (runs_folder, config_folder) = (folder("runs")?, folder("configs")?);
    rule_data.write_configs_to(&config_folder).map_err(|failure| failure.to_string())?;
    for (name, text) in CLEAN_FILES {
        std::fs::write(root.join(name), text).map_err(|failure| failure.to_string())?;
    }
    let request = Request {
        root: &root,
        files: &CLEAN_FILES.map(|(name, _)| name.to_owned()),
        whole_folders: None,
        compared_roots: &[&root],
        config_folder: &config_folder,
        build_folder: &runs_folder,
        rule_data: &rule_data,
        pace: Pace::AllAtOnce,
    };
    let answer = judge(&request, &Bench::new(&runs_folder, LINTER_DEADLINE));
    let silent = answer.notes.iter().chain(&answer.broken);
    Ok(silent.map(|note| format!("{} cannot run these rules: {}", note.linter.name(), note.words)).collect())
}
