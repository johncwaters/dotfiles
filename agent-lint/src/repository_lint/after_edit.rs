use super::checkout::WorkFolder;
use super::engine::Bench;
use super::shown::{Owned, owned_at};
use super::{Finding, Pace, Request, circles, judge};
use crate::git::git_answer;
use crate::judge::RuleGrowth;
use crate::language::extension_of;
use crate::linters::owners::repository_of;
use crate::linters::rule_data::RuleData;
use crate::linters::{Linter, linters_for};
use crate::rule::Stage;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LINTER_DEADLINE: Duration = Duration::from_secs(8);
const DIFF_OF_ONE_FILE: [&str; 6] = ["diff", "-U0", "--no-color", "--no-ext-diff", "--no-textconv", "--inter-hunk-context=0"];

pub struct EditedFile {
    pub read_path: String,
    pub written_path: String,
}

struct ChangedLines(Option<Vec<Range<usize>>>);

fn needs_the_whole_repository(file_path: &Path) -> bool {
    let extension = extension_of(&file_path.to_string_lossy()).unwrap_or_default();
    linters_for(&extension).iter().any(|linter| [Linter::Oxlint, Linter::Ruff].contains(linter))
}

fn with_a_real_folder(file_path: &Path) -> Option<PathBuf> {
    Some(file_path.parent()?.canonicalize().ok()?.join(file_path.file_name()?))
}

fn path_in(root: &Path, file_path: &Path) -> Option<String> {
    Some(file_path.strip_prefix(root).ok()?.to_str()?.to_owned())
}

fn added_lines_in(hunk_header: &str) -> Option<Range<usize>> {
    let (added, _) = hunk_header.strip_prefix("@@ -")?.split_once(" +")?.1.split_once(" @@")?;
    let (start, count) = added.split_once(',').unwrap_or((added, "1"));
    let first: usize = start.parse().ok()?;
    Some(first..first + count.parse::<usize>().ok()?)
}

impl ChangedLines {
    fn since_the_last_commit(root: &Path, file_path: &str, read_path: Option<&str>) -> Option<Self> {
        git_answer(root, &["rev-parse", "--git-dir"]).ok()?;
        let committed = |known: &&str| git_answer(root, &["cat-file", "-e", &format!("HEAD:{known}")]).is_ok();
        let Some(earlier_path) = [Some(file_path), read_path].into_iter().flatten().find(committed) else {
            return Some(Self(None));
        };
        let earlier = format!("HEAD:{earlier_path}");
        let compared = git_answer(root, &[DIFF_OF_ONE_FILE.as_slice(), &[&earlier, "--", file_path]].concat());
        Some(Self(Some(compared.unwrap_or_default().lines().filter_map(added_lines_in).collect())))
    }

    fn include(&self, line: usize) -> bool {
        self.0.as_ref().is_none_or(|ranges| ranges.iter().any(|range| range.contains(&line)))
    }
}

fn edits_by_repository(edited: &[EditedFile]) -> BTreeMap<PathBuf, BTreeMap<String, ChangedLines>> {
    let mut lines_by_repository: BTreeMap<PathBuf, BTreeMap<String, ChangedLines>> = BTreeMap::new();
    for EditedFile { read_path, written_path } in edited {
        let Some(written) = Path::new(written_path).canonicalize().ok().filter(|written| needs_the_whole_repository(written)) else {
            continue;
        };
        let Some((root, file_path)) = repository_of(&written).and_then(|root| Some((root, path_in(root, &written)?))) else {
            continue;
        };
        let earlier_path = with_a_real_folder(Path::new(read_path)).and_then(|read| path_in(root, &read));
        let Some(changed_lines) = ChangedLines::since_the_last_commit(root, &file_path, earlier_path.as_deref()) else {
            continue;
        };
        lines_by_repository.entry(root.to_owned()).or_default().insert(file_path, changed_lines);
    }
    lines_by_repository
}

fn findings_in(root: &Path, files: &[String], rule_data: &RuleData, is_changed: impl Fn(&str, usize) -> bool) -> Option<Vec<Finding>> {
    let work = WorkFolder::create(false).ok()?;
    rule_data.write_configs_to(&work.path).ok()?;
    let request = Request { root, files, whole_folders: None, compared_roots: &[root], config_folder: &work.path, build_folder: &work.path, rule_data, pace: Pace::AllAtOnce };
    let bench = Bench::new(&work.path, LINTER_DEADLINE);
    let on_changed_lines = judge(&request, &bench).findings.into_iter().filter(|finding| is_changed(&finding.path, finding.line));
    Some(on_changed_lines.chain(circles(&request, LINTER_DEADLINE, &is_changed).findings).collect())
}

fn growth_of(owned: &Owned) -> RuleGrowth {
    RuleGrowth {
        rule: owned.rule,
        language: owned.language,
        file_path: owned.finding.path.clone(),
        added: 1,
        new_lines: vec![owned.shown()],
        gone_lines: Vec::new(),
        is_second_reading: owned.is_second_reading,
    }
}

pub fn growths_after(edited: &[EditedFile]) -> Vec<RuleGrowth> {
    let rule_data = RuleData::built_in();
    let mut growths = Vec::new();
    for (root, lines_by_file) in edits_by_repository(edited) {
        let files: Vec<String> = lines_by_file.keys().cloned().collect();
        let is_changed = |file_path: &str, line: usize| lines_by_file.get(file_path).is_some_and(|changed_lines| changed_lines.include(line));
        let found = findings_in(&root, &files, &rule_data, is_changed).unwrap_or_default();
        growths.extend(owned_at(Stage::AfterEdit, &root, found).iter().map(growth_of));
    }
    growths
}
