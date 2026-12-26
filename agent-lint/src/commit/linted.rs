use crate::git::{git_answer, listed_paths};
use crate::language::{extension_of, file_name_of};
use crate::linters::linters_for;
use crate::linters::reports::UNPARSED_CODE;
use crate::linters::rule_data::RuleData;
use crate::repository_lint::checkout::{Checkouts, is_a_type_config};
use crate::repository_lint::engine::Bench;
use crate::repository_lint::growths::{CodeGrowth, growths_by_code};
use crate::repository_lint::shown::owned_at;
use crate::repository_lint::{Answer, Finding, Note, NoteScope, Pace, Request, circles, is_leaked_any, is_under, judge};
use crate::rule::Stage;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LINTER_DEADLINE: Duration = Duration::from_mins(1);
const PARTIAL_CLONE_SETTINGS: &str = r"^(extensions\.partialclone|remote\..*\.promisor)$";
const MISSES_FILES: &str = "no linter ran: this partial clone has not fetched every file they read";

pub struct Linted {
    pub growths: Vec<CodeGrowth>,
    pub unjudged: Vec<String>,
}

#[derive(Default)]
struct Compared {
    before: Vec<Finding>,
    after: Vec<Finding>,
    unjudged: Vec<String>,
}

struct Pass {
    files: Vec<String>,
    whole_folders: Option<Vec<String>>,
}

struct Comparison<'comparison> {
    checkouts: &'comparison Checkouts,
    rule_data: &'comparison RuleData,
    config_folder: PathBuf,
    build_folders: [PathBuf; 2],
    bench: Bench<'comparison>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tree {
    Before,
    After,
}

const PROJECT_MANIFESTS: [&str; 2] = ["package.json", "Cargo.toml"];
const MISSING_OBJECT_CLUES: [&str; 6] = ["unable to read", "missing", "promisor", "lazy fetch", "could not read", "not a valid object"];

fn may_be_linted(file_path: &str) -> bool {
    let is_manifest = is_a_type_config(file_path) || PROJECT_MANIFESTS.contains(&file_name_of(file_path));
    is_manifest || extension_of(file_path).is_none_or(|extension| extension == "rs" || !linters_for(&extension).is_empty())
}

fn tracked_files_a_folder_walk_skips(repository: &Path) -> Result<Vec<String>, String> {
    Ok(listed_paths(&git_answer(repository, &["ls-files", "-z", "--cached", "--ignored", "--exclude-standard"])?))
}

fn is_script_manifest_above(file_path: &str, whole_folders: &[String]) -> bool {
    if !is_a_type_config(file_path) && file_name_of(file_path) != PROJECT_MANIFESTS[0] {
        return false;
    }
    let folder = Path::new(file_path).parent().and_then(Path::to_str).filter(|part| !part.is_empty()).unwrap_or(".");
    whole_folders.iter().any(|whole| is_under(whole, folder))
}

fn passes_over(changed_paths: &[String], whole_folders: &[String], tracked_but_ignored: Vec<String>) -> Vec<Pass> {
    let is_in_a_whole_folder = |file_path: &String| whole_folders.iter().any(|folder| is_under(file_path, folder));
    let joins_whole_folder = |file_path: &String| is_in_a_whole_folder(file_path) || is_script_manifest_above(file_path, whole_folders);
    let lintable = changed_paths.iter().filter(|file_path| may_be_linted(file_path)).cloned();
    let (in_whole_folders, others): (Vec<String>, Vec<String>) = lintable.partition(joins_whole_folder);
    let linted_whole = whole_folders.iter().cloned().chain(tracked_but_ignored.into_iter().filter(is_in_a_whole_folder)).collect();
    let passes = [Pass { files: in_whole_folders, whole_folders: Some(linted_whole) }, Pass { files: others, whole_folders: None }];
    passes.into_iter().filter(|pass| !pass.files.is_empty()).collect()
}

fn described(note: &Note) -> String {
    format!("{}: {}", note.linter.name(), note.words)
}

fn unparsed_in(answer: &Answer) -> BTreeSet<String> {
    answer.findings.iter().filter(|finding| finding.code == UNPARSED_CODE).map(|finding| finding.path.clone()).collect()
}

fn notes_of_one_tree_alone(before: &Answer, after: &Answer) -> Vec<Note> {
    let missing_from = |others: &[Note], notes: &[Note]| notes.iter().filter(|note| !others.contains(note)).cloned().collect::<Vec<_>>();
    [missing_from(&after.notes, &before.notes), missing_from(&before.notes, &after.notes)].concat()
}

fn compared(before: Answer, after: Answer) -> Compared {
    let one_sided_notes = notes_of_one_tree_alone(&before, &after);
    let [unparsed_before, unparsed_after] = [&before, &after].map(unparsed_in);
    let is_judged_in_both = |finding: &Finding| {
        let is_unproven_leak = is_leaked_any(&finding.code) && [&before, &after].iter().any(|answer| answer.unresolved_paths.contains(&finding.path));
        let is_unread = finding.code != UNPARSED_CODE && [&unparsed_before, &unparsed_after].iter().any(|unparsed| unparsed.contains(&finding.path));
        !one_sided_notes.iter().any(|note| note.covers(finding)) && !is_unproven_leak && !is_unread
    };
    let is_already_noted = |file_path: &&String| after.notes.iter().any(|note| note.scope == NoteScope::LeakedAnyIn((*file_path).clone()));
    let is_a_lost_leak = |finding: &&Finding| is_leaked_any(&finding.code) && after.unresolved_paths.contains(&finding.path);
    let paths_of_lost_leaks: BTreeSet<&String> = before.findings.iter().filter(is_a_lost_leak).map(|finding| &finding.path).filter(|file_path| !is_already_noted(file_path)).collect();
    let lost_leak_notes = paths_of_lost_leaks.into_iter().map(|file_path| format!("{file_path} now uses types that do not resolve, so its leaked any was not compared"));
    let unparsed_notes = unparsed_before.iter().map(|file_path| format!("{file_path} did not parse before this change"));
    let unjudged = after.notes.iter().chain(&before.notes).map(described).chain(unparsed_notes).chain(lost_leak_notes).collect();
    let [earlier, later] = [&before, &after].map(|answer| answer.findings.iter().filter(|finding| is_judged_in_both(finding)).cloned().collect());
    Compared { before: earlier, after: later, unjudged }
}

fn sound(answer: Answer) -> Result<Answer, String> {
    let complaints: Vec<String> = answer.broken.iter().map(|note| format!("{} did not run: {}", note.linter.name(), note.words)).collect();
    if complaints.is_empty() { Ok(answer) } else { Err(complaints.join("; ")) }
}

impl Comparison<'_> {
    fn in_tree<Judged>(&self, tree: Tree, pass: &Pass, judged: impl FnOnce(&Request) -> Judged) -> Judged {
        let [before, after] = [self.checkouts.before.as_path(), self.checkouts.after.as_path()];
        let (root, build_folder) = if tree == Tree::Before { (before, &self.build_folders[0]) } else { (after, &self.build_folders[1]) };
        judged(&Request {
            root,
            files: &pass.files,
            whole_folders: pass.whole_folders.as_deref(),
            compared_roots: &[root, before, after],
            config_folder: &self.config_folder,
            build_folder,
            rule_data: self.rule_data,
            pace: Pace::OneAtATime,
        })
    }

    fn linted(&self, passes: &[Pass]) -> Result<Vec<Compared>, String> {
        let lint = |tree: Tree, pass: &Pass| sound(self.in_tree(tree, pass, |request| judge(request, &self.bench)));
        let answers = passes.iter().map(|pass| lint(Tree::After, pass)).collect::<Result<Vec<Answer>, String>>()?;
        if answers.iter().all(|answer| answer.findings.is_empty()) {
            return Ok(answers.into_iter().map(|answer| Compared { unjudged: answer.notes.iter().map(described).collect(), ..Compared::default() }).collect());
        }
        let both = || passes.iter().zip(answers).map(|(pass, after)| Ok(compared(lint(Tree::Before, pass)?, after))).collect();
        self.checkouts.with_the_later_type_configs(both)?
    }

    fn circled(&self, changed_paths: &[String]) -> Compared {
        let pass = Pass { files: changed_paths.to_vec(), whole_folders: None };
        let after = self.in_tree(Tree::After, &pass, |request| circles(request, LINTER_DEADLINE, |_, _| true));
        if after.findings.is_empty() {
            return Compared { unjudged: after.notes.iter().map(described).collect(), ..Compared::default() };
        }
        compared(self.in_tree(Tree::Before, &pass, |request| circles(request, LINTER_DEADLINE, |_, _| true)), after)
    }
}

fn is_missing_object_error(failure: &str) -> bool {
    let is_checkout = failure.starts_with("git read-tree failed:") || failure.starts_with("git checkout-index failed:");
    let lowered = failure.to_ascii_lowercase();
    is_checkout && MISSING_OBJECT_CLUES.iter().any(|clue| lowered.contains(clue))
}

fn is_a_partial_clone(repository: &Path) -> bool {
    git_answer(repository, &["config", "--get-regexp", PARTIAL_CLONE_SETTINGS]).is_ok()
}

pub fn linted(trees: [&str; 2], changed_paths: &[String], whole_folders: &[String], rule_data: &RuleData) -> Result<Linted, String> {
    let repository = PathBuf::from(git_answer(Path::new("."), &["rev-parse", "--show-toplevel"])?.trim_end());
    let passes = passes_over(changed_paths, whole_folders, tracked_files_a_folder_walk_skips(&repository)?);
    if passes.is_empty() {
        return Ok(Linted { growths: Vec::new(), unjudged: Vec::new() });
    }
    let checkouts = match Checkouts::of(&repository, trees, changed_paths) {
        Ok(made) => made,
        Err(failure) if is_missing_object_error(&failure) && is_a_partial_clone(&repository) => return Ok(Linted { growths: Vec::new(), unjudged: vec![MISSES_FILES.to_owned()] }),
        Err(failure) => return Err(failure),
    };
    let (runs_folder, config_folder) = (checkouts.folder("runs")?, checkouts.folder("configs")?);
    rule_data.write_configs_to(&config_folder).map_err(|failure| failure.to_string())?;
    let build_folders = [checkouts.folder("before-build")?, checkouts.folder("after-build")?];
    let comparison = Comparison { checkouts: &checkouts, rule_data, config_folder, build_folders, bench: Bench::new(&runs_folder, LINTER_DEADLINE) };
    let mut comparisons = comparison.linted(&passes)?;
    comparisons.push(comparison.circled(changed_paths));
    let mut whole = Compared::default();
    for part in comparisons {
        whole.before.extend(part.before);
        whole.after.extend(part.after);
        whole.unjudged.extend(part.unjudged);
    }
    let mut told = HashSet::new();
    whole.unjudged.retain(|note| told.insert(note.clone()));
    let [before, after] = [(&checkouts.before, whole.before), (&checkouts.after, whole.after)].map(|(root, findings)| owned_at(Stage::Commit, root, findings));
    Ok(Linted { growths: growths_by_code(before, after), unjudged: whole.unjudged })
}
