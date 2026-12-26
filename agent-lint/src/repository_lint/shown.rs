use super::Finding;
use crate::file_kind::FileKinds;
use crate::judge::NewLine;
use crate::language::Language;
use crate::linters::growths::{adjusted_message, growth_language, line_text, weight_of};
use crate::linters::owners::Owners;
use crate::rule::{Rule, Stage};
use crate::rules;
use crate::text::{Lines, fingerprint_of, shortened};
use std::collections::BTreeMap;
use std::path::Path;

const MAX_SHOWN_CODE_CHARACTERS: usize = 100;
const MAX_SHOWN_MESSAGE_CHARACTERS: usize = 200;

pub struct Owned {
    pub finding: Finding,
    pub rule: &'static Rule,
    pub weight: usize,
    pub is_second_reading: bool,
    pub language: Language,
    pub line_text: String,
}

impl Owned {
    pub fn shown(&self) -> NewLine {
        let Finding { path, line, code, message, .. } = &self.finding;
        let written = shortened(&self.line_text, MAX_SHOWN_CODE_CHARACTERS);
        let shown = format!("{path}:{line} {written}\n      ^ {code}: {}", shortened(message, MAX_SHOWN_MESSAGE_CHARACTERS));
        NewLine { fingerprint: fingerprint_of(&shown), shown, count: self.weight }
    }
}

fn owned_in_file(stage: Stage, root: &Path, file_path: &str, findings: Vec<Finding>) -> Vec<Owned> {
    let text = std::fs::read(root.join(file_path)).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let kinds = FileKinds::of_path(file_path).with_header_of(&text);
    let language = growth_language(Language::of_file(file_path, &text).unwrap_or(Language::OtherScript));
    let lines = Lines::of(&text);
    let owned = findings.into_iter().filter_map(|mut finding| {
        let line = line_text(&lines, finding.line);
        let adjusted = adjusted_message(finding.linter, &finding.code, &lines, finding.line, &finding.message)?;
        finding.message = adjusted.into_owned();
        let owner = Owners::at(stage, rules::ALL, finding.linter).owner_of(&finding.code, line, &kinds)?;
        let weight = weight_of(&finding.message, owner.weight);
        Some(Owned { rule: owner.rule, weight, is_second_reading: owner.is_second_reading, language, line_text: line.to_owned(), finding })
    });
    owned.collect()
}

pub fn owned_at(stage: Stage, root: &Path, findings: Vec<Finding>) -> Vec<Owned> {
    let mut findings_by_file: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
    for finding in findings {
        findings_by_file.entry(finding.path.clone()).or_default().push(finding);
    }
    findings_by_file.into_iter().flat_map(|(file_path, found)| owned_in_file(stage, root, &file_path, found)).collect()
}
