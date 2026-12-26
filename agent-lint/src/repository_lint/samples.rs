use super::checkout::WorkFolder;
use super::engine::Bench;
use super::shown::{Owned, owned_at};
use super::{Pace, Request, circles, judge};
use crate::language::Language;
use crate::linters::commands::missing_linters;
use crate::linters::rule_data::RuleData;
use crate::linters::{LinterSample, failures_at_a_write, linter_samples_of};
use crate::rule::{Rule, Stage};
use std::fmt::Write;
use std::path::Path;
use std::time::Duration;

const LINTER_DEADLINE: Duration = Duration::from_mins(5);
const PROJECT_FILES: [(&str, &str); 2] = [
    ("tsconfig.json", r#"{ "compilerOptions": { "strict": true, "module": "preserve", "target": "es2024", "noEmit": true, "types": [] } }"#),
    ("Cargo.toml", "[package]\nname = \"samples\"\nversion = \"0.0.1\"\nedition = \"2024\"\n\n[lib]\npath = \"lib.rs\"\n"),
];
const LINTER_CONFIGS: [(&str, &str); 2] = [("biome.json", "{}"), ("ruff.toml", "[lint]\nselect = [\"E4\"]\n")];
const NEIGHBOURS: [(&str, &str); 2] = [("deck.ts", "import * as card from './card';\n\nexport type Deck = { size: number };\nexport const deck = card;\n"), ("table.ts", "export const table = 1;\n")];

fn extension_for(language: Language) -> Option<&'static str> {
    match language {
        Language::TypeScript => Some("ts"),
        Language::Tsx => Some("tsx"),
        Language::Python => Some("py"),
        Language::Shell => Some("sh"),
        Language::Rust => Some("rs"),
        _ => None,
    }
}

fn written_samples(root: &Path, samples: &[LinterSample]) -> std::io::Result<Vec<String>> {
    let mut library = String::new();
    let mut file_paths = Vec::new();
    for (index, sample) in samples.iter().enumerate() {
        let folder = format!("sample-{index}");
        let file_path = format!("{folder}/card.{}", extension_for(sample.language).unwrap_or("txt"));
        std::fs::create_dir(root.join(&folder))?;
        std::fs::write(root.join(&file_path), format!("{}\n", sample.code))?;
        if sample.language == Language::Rust {
            writeln!(library, "#[path = \"{file_path}\"]\npub mod sample_{index};").map_err(std::io::Error::other)?;
        }
        for (name, text) in NEIGHBOURS {
            std::fs::write(root.join(&folder).join(name), text)?;
        }
        file_paths.push(file_path);
    }
    std::fs::write(root.join("lib.rs"), library)?;
    Ok(file_paths)
}

fn failure_of(sample: &LinterSample, file_path: &str, refused: &[Owned]) -> Option<String> {
    let is_refused = refused.iter().any(|owned| owned.rule.id == sample.rule.id && owned.finding.path == file_path);
    let expectation = if sample.should_be_refused { "be refused and passed" } else { "pass and was refused" };
    (is_refused != sample.should_be_refused).then(|| format!("{} sample should {expectation} at the commit:\n{}", sample.rule.id, sample.code))
}

fn failures_in_a_repository(work: &WorkFolder, name: &str, project_files: &[(&str, &str)], samples: &[LinterSample]) -> Result<Vec<String>, String> {
    let words_of = |failure: std::io::Error| failure.to_string();
    let folder = |part: &str| {
        let path = work.path.join(format!("{name}-{part}"));
        std::fs::create_dir(&path).map(|()| path).map_err(words_of)
    };
    let root = work.isolated_slot(&format!("{name}-root"))?;
    std::fs::create_dir(&root).map_err(words_of)?;
    let (runs_folder, config_folder) = (folder("runs")?, folder("configs")?);
    for (file_name, text) in project_files {
        std::fs::write(root.join(file_name), text).map_err(words_of)?;
    }
    let files = written_samples(&root, samples).map_err(words_of)?;
    let rule_data = RuleData::built_in();
    rule_data.write_configs_to(&config_folder).map_err(words_of)?;
    let request =
        Request { root: &root, files: &files, whole_folders: None, compared_roots: &[&root], config_folder: &config_folder, build_folder: &runs_folder, rule_data: &rule_data, pace: Pace::OneAtATime };
    let answer = judge(&request, &Bench::new(&runs_folder, LINTER_DEADLINE));
    let silent = answer.notes.iter().chain(&answer.broken).map(|note| format!("{} did not judge its samples: {}", note.linter.name(), note.words)).collect::<Vec<_>>();
    let found = [answer.findings, circles(&request, LINTER_DEADLINE, |_, _| true).findings].concat();
    let refused = owned_at(Stage::Commit, &root, found);
    Ok(samples.iter().zip(&files).filter_map(|(sample, file_path)| failure_of(sample, file_path, &refused)).chain(silent).collect())
}

fn failures_at_the_commit(rules: &[&'static Rule]) -> Result<Vec<String>, String> {
    let samples = linter_samples_of(rules, |stage| stage != Stage::Write);
    let (with_own_rules, others): (Vec<_>, Vec<_>) = samples.into_iter().partition(|sample| sample.rule.follows_the_repository());
    let work = WorkFolder::create()?;
    let mut failures = failures_in_a_repository(&work, "plain", &PROJECT_FILES, &others)?;
    failures.extend(failures_in_a_repository(&work, "configured", &LINTER_CONFIGS, &with_own_rules)?);
    Ok(failures)
}

pub fn failures_through_linters(rules: &[&'static Rule]) -> Vec<String> {
    let missing = missing_linters();
    if !missing.is_empty() {
        return vec![format!("not installed, so their samples were not run: {}", missing.join(", "))];
    }
    let mut failures = failures_at_a_write(rules);
    failures.extend(failures_at_the_commit(rules).unwrap_or_else(|reason| vec![format!("the samples a commit judges were not run: {reason}")]));
    failures
}
