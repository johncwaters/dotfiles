mod linted;
mod moves;
mod trees;

use crate::build::SOURCE_HASH;
use crate::judge::{IS_TOO_LARGE, IS_UNREADABLE, Losses, Refusal, RuleGrowth, refused_commit};
use crate::language::may_be_judged;
use crate::linters::rule_data::RuleData;
use crate::repository_lint::growths::{CodeGrowth, joined};
use crate::rules;
use linted::linted;
use moves::without_moved_lines;
use serde_json::{Value, json};
use std::path::Path;
use trees::{Blobs, ChangedContent};

pub struct Verdict {
    refusals: Vec<Refusal>,
    unjudged: Vec<String>,
    counts: Vec<Value>,
}

pub struct Question<'words> {
    pub base_tree: &'words str,
    pub head_tree: &'words str,
    pub whole_folders: Vec<String>,
    pub rule_folder: Option<&'words str>,
}

impl<'words> Question<'words> {
    pub fn of([base_tree, head_tree]: [&'words str; 2], options: &[&'words str]) -> Option<Self> {
        let mut question = Self { base_tree, head_tree, whole_folders: Vec::new(), rule_folder: None };
        for option in options.chunks(2) {
            match option {
                ["--whole", folder] => question.whole_folders.push((*folder).to_owned()),
                ["--rules", folder] => question.rule_folder = Some(folder),
                _ => return None,
            }
        }
        Some(question)
    }
}

impl Verdict {
    pub fn is_clean(&self) -> bool {
        self.refusals.is_empty()
    }

    pub fn refusal_rules(&self) -> Vec<String> {
        self.refusals.iter().map(|refusal| refusal.rule.id.to_owned()).collect()
    }

    pub fn unjudged(&self) -> &[String] {
        &self.unjudged
    }

    pub fn to_json(&self) -> Value {
        let described = self.refusals.iter().map(|refusal| json!({ "rule": refusal.rule.id, "files": refusal.file_paths, "added": refusal.added, "lines": refusal.shown, "text": refusal.text }));
        json!({ "source": SOURCE_HASH, "refusals": described.collect::<Vec<_>>(), "unjudged": self.unjudged, "counts": self.counts })
    }
}

fn counts_of(read_here: &[RuleGrowth], by_linters: &[CodeGrowth]) -> Vec<Value> {
    let own_counts = rules::ALL.iter().map(|rule| (rule.id, rule.id, read_here.iter().filter(|growth| growth.rule.id == rule.id).map(|growth| growth.added).sum::<i64>()));
    let linted_counts = by_linters.iter().map(|growth| (growth.rule.id, growth.code.as_str(), growth.added));
    own_counts.chain(linted_counts).filter(|(.., added)| *added > 0).map(|(rule, code, added)| json!({ "rule": rule, "code": code, "added": added })).collect()
}

pub fn verdict(repository: &Path, question: &Question) -> Result<Verdict, String> {
    let Question { base_tree, head_tree, whole_folders, rule_folder } = question;
    let rule_data = rule_folder.map_or_else(|| Ok(RuleData::built_in()), |folder| RuleData::read_from(Path::new(folder)))?;
    let mut blobs = Blobs::open(repository, [base_tree, head_tree])?;
    let files = blobs.changed_files()?;
    let mut growths = Vec::new();
    let mut unjudged = Vec::new();
    for changed in &files {
        match blobs.change_of(changed)? {
            ChangedContent::Small(change) => match change.growths(rules::ALL, Losses::Counted) {
                Ok(found) => growths.extend(found),
                Err(IS_UNREADABLE) => return Err(format!("{}: {IS_UNREADABLE}", changed.file_path)),
                Err(reason) => unjudged.push(format!("{}: {reason}", changed.file_path)),
            },
            ChangedContent::Oversized { before, after } => {
                growths.extend(rules::growth_of_oversized(&changed.file_path, &before, &after));
                if may_be_judged(&changed.file_path) {
                    unjudged.push(format!("{}: {IS_TOO_LARGE}", changed.file_path));
                }
            }
        }
    }
    blobs.close()?;
    let read_here = without_moved_lines(growths);
    let changed_paths: Vec<String> = files.into_iter().map(|changed| changed.file_path).collect();
    let by_linters = linted([base_tree, head_tree], &changed_paths, whole_folders, &rule_data)?;
    unjudged.extend(by_linters.unjudged);
    let counts = counts_of(&read_here, &by_linters.growths);
    Ok(Verdict { refusals: refused_commit(&joined(read_here, by_linters.growths), rules::ALL), unjudged, counts })
}
