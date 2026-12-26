mod moves;
mod trees;

use crate::build::SOURCE_HASH;
use crate::judge::{IS_TOO_LARGE, IS_UNREADABLE, Losses, Refusal, refused_commit};
use crate::language::may_be_judged;
use crate::rules;
use moves::without_moved_lines;
use serde_json::{Value, json};
use std::path::Path;
use trees::{Blobs, changed_files};

pub struct Verdict {
    refusals: Vec<Refusal>,
    unjudged: Vec<String>,
}

impl Verdict {
    pub fn is_clean(&self) -> bool {
        self.refusals.is_empty()
    }

    pub fn to_json(&self) -> Value {
        let described = self.refusals.iter().map(|refusal| json!({ "rule": refusal.rule.id, "files": refusal.file_paths, "added": refusal.added, "lines": refusal.shown, "text": refusal.text }));
        json!({ "source": SOURCE_HASH, "refusals": described.collect::<Vec<_>>(), "unjudged": self.unjudged })
    }
}

pub fn verdict(repository: &Path, base_tree: &str, head_tree: &str) -> Result<Verdict, String> {
    let files = changed_files(repository, base_tree, head_tree)?;
    let mut blobs = Blobs::open(repository)?;
    let mut growths = Vec::new();
    let mut unjudged = Vec::new();
    for changed in &files {
        let judged = blobs.change_of(changed)?.ok_or(IS_TOO_LARGE).and_then(|change| change.growths(rules::ALL, Losses::Counted));
        match judged {
            Ok(found) => growths.extend(found),
            Err(IS_TOO_LARGE) if !may_be_judged(&changed.file_path) => {}
            Err(IS_UNREADABLE) => return Err(format!("{}: {IS_UNREADABLE}", changed.file_path)),
            Err(reason) => unjudged.push(format!("{}: {reason}", changed.file_path)),
        }
    }
    blobs.close()?;
    Ok(Verdict { refusals: refused_commit(&without_moved_lines(growths), rules::ALL), unjudged })
}
