use super::engine::{Bench, Silence, first_words_of};
use super::{Answer, Finding, Request, is_under};
use crate::language::{extension_of, is_test_file};
use crate::linters::Linter;
use crate::linters::programs::{cargo_program, is_a_mise_shim_dir};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "Cargo.toml";
const JUDGED_BY_CLIPPY: &str = "# env-dep:CLIPPY_CONF_DIR=";
const LEFT_OUT: &str = "this rule set leaves Rust out, since judging it runs the crate's build scripts";
const LINT_ALLOWED_IN_TESTS: &str = "clippy::unwrap_used";
const CRASH_CLUES: [&str; 12] = [
    "killed by signal",
    "(signal:",
    "internal compiler error",
    "thread 'rustc' panicked",
    "we would appreciate a bug report",
    "rustc -vv",
    "failed to run `rustc`",
    "no such command: clippy",
    "cargo is not installed",
    "segmentation fault",
    "its answer is ",
    "stack overflow",
];
const BUILD_FAILURE_CLUES: [&str; 27] = [
    "failed to parse manifest",
    "failed to select a version",
    "no matching package",
    "failed to get ",
    "needs to be updated",
    "is required",
    "failed to run custom build command",
    "could not compile",
    "does not exist",
    "in a workspace",
    "virtual manifest",
    "no targets specified",
    "cannot find",
    "failed to load source",
    "failed to resolve",
    "offline",
    "failed to read",
    "not a member",
    "edition",
    "cargo.toml",
    "toml parse error",
    "key with no value",
    "is not supported by",
    "is not installed",
    "is unstable",
    "expected ",
    "rust-toolchain",
];

struct Workspace {
    root: PathBuf,
    path: String,
    crate_names: Vec<String>,
    build_folder: PathBuf,
}

fn crate_folder_of(root: &Path, file_path: &str) -> Option<PathBuf> {
    Path::new(file_path).ancestors().skip(1).find(|folder| root.join(folder).join(MANIFEST).exists()).map(Path::to_owned)
}

fn crate_folders(request: &Request, files: &[String]) -> BTreeSet<PathBuf> {
    let known = request.compared_roots.iter().flat_map(|compared| files.iter().filter_map(|file_path| crate_folder_of(compared, file_path)));
    known.map(|folder| request.root.join(folder)).filter(|folder| folder.join(MANIFEST).exists()).collect()
}

fn cargo(folder: &Path) -> Result<Command, Silence> {
    let binary = cargo_program().ok_or_else(|| Silence::Fatal("cargo is not installed".to_owned()))?;
    let mut command = Command::new(&binary);
    if let Some(bin_dir) = binary.parent() {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let filtered = std::env::split_paths(&existing).filter(|entry| !entry.as_os_str().is_empty() && !is_a_mise_shim_dir(entry));
        let combined = std::iter::once(bin_dir.to_path_buf()).chain(filtered);
        if let Ok(search_path) = std::env::join_paths(combined) {
            command.env("PATH", search_path);
        }
    }
    command.current_dir(folder).env("CARGO_NET_OFFLINE", "true").env("RUSTUP_AUTO_INSTALL", "0").env_remove("RUSTC_WRAPPER");
    Ok(command)
}

fn is_a_crash(words: &str) -> bool {
    let lowered = words.to_ascii_lowercase();
    CRASH_CLUES.iter().any(|clue| lowered.contains(clue))
}

fn is_a_crate_build_failure(words: &str) -> bool {
    let lowered = words.to_ascii_lowercase();
    !is_a_crash(words) && BUILD_FAILURE_CLUES.iter().any(|clue| lowered.contains(clue))
}

fn build_failure_as_note(silence: Silence) -> Silence {
    match silence {
        Silence::Crashed(words) if is_a_crate_build_failure(&words) => Silence::CannotJudge(words),
        other => other,
    }
}

fn expand_dependent_crates(packages: &[Value], seeds: Vec<String>) -> Vec<String> {
    let mut selected: BTreeSet<String> = seeds.iter().cloned().collect();
    let mut pending = seeds;
    while let Some(changed_name) = pending.pop() {
        for package in packages {
            let Some(member_name) = package["name"].as_str() else {
                continue;
            };
            let depends_on_changed = package["dependencies"].as_array().is_some_and(|dependencies| dependencies.iter().any(|dependency| dependency["name"].as_str() == Some(changed_name.as_str())));
            if depends_on_changed && selected.insert(member_name.to_owned()) {
                pending.push(member_name.to_owned());
            }
        }
    }
    selected.into_iter().collect()
}

fn described_crate(bench: &Bench, crate_folder: &Path, is_manifest_changed: bool) -> Result<(PathBuf, Vec<String>), Silence> {
    let mut command = cargo(crate_folder)?;
    command.args(["metadata", "--offline", "--no-deps", "--format-version=1"]);
    let answer = bench.start(Linter::Clippy, command)?.answer_requiring_success().map_err(build_failure_as_note)?;
    let metadata: Value = serde_json::from_str(&answer).map_err(|failure| Silence::Crashed(failure.to_string()))?;
    let workspace_root = PathBuf::from(metadata["workspace_root"].as_str().unwrap_or_default());
    let manifest = crate_folder.join(MANIFEST);
    let packages = metadata["packages"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is_workspace_root = crate_folder == workspace_root || crate_folder.canonicalize().ok().as_deref() == Some(workspace_root.as_path());
    let is_here = |package: &&Value| package["manifest_path"].as_str().map(Path::new) == Some(manifest.as_path());
    let mut names: Vec<String> =
        if is_manifest_changed && is_workspace_root { Vec::new() } else { packages.iter().filter(is_here).filter_map(|package| package["name"].as_str()).map(str::to_owned).collect() };
    if names.is_empty() {
        names = packages.iter().filter_map(|package| package["name"].as_str()).map(str::to_owned).collect();
    }
    Ok((workspace_root, expand_dependent_crates(packages, names)))
}

fn path_in(request: &Request, folder: &Path) -> String {
    folder.strip_prefix(request.root).unwrap_or(folder).to_string_lossy().into_owned()
}

fn workspaces_of(request: &Request, bench: &Bench, files: &[String], answer: &mut Answer) -> Vec<Workspace> {
    let mut crates_by_workspace: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    for crate_folder in crate_folders(request, files) {
        let relative = path_in(request, &crate_folder);
        let manifest_path = if relative.is_empty() { MANIFEST.to_owned() } else { format!("{relative}/{MANIFEST}") };
        let is_manifest_changed = files.iter().any(|file_path| file_path == &manifest_path);
        match described_crate(bench, &crate_folder, is_manifest_changed) {
            Ok((workspace_root, crate_names)) => crates_by_workspace.entry(workspace_root).or_default().extend(crate_names),
            Err(silence) => answer.keep_silence(request, Linter::Clippy, Some(&relative), silence),
        }
    }
    let named = crates_by_workspace.into_iter().filter(|(_, crate_names)| !crate_names.is_empty()).enumerate();
    let workspace = |(index, (root, crate_names)): (usize, (PathBuf, BTreeSet<String>))| Workspace {
        path: path_in(request, &root),
        root,
        crate_names: crate_names.into_iter().collect(),
        build_folder: request.build_folder.join(format!("workspace-{index}")),
    };
    named.map(workspace).collect()
}

fn installed_clippy(request: &Request, bench: &Bench) -> Result<String, Silence> {
    let mut command = cargo(request.build_folder)?;
    command.args(["clippy", "--version"]);
    bench.start(Linter::Clippy, command)?.answer_requiring_success()
}

fn place_of(message: &Value) -> Option<(&str, usize)> {
    let spans = message["spans"].as_array()?;
    let span = spans.iter().find(|span| span["is_primary"] == true).or_else(|| spans.first())?;
    Some((span["file_name"].as_str()?, usize::try_from(span["line_start"].as_u64()?).ok()?))
}

fn is_internal_compiler_error(message: &Value) -> bool {
    let level = message["level"].as_str().unwrap_or_default().to_ascii_lowercase();
    let words = message["message"].as_str().unwrap_or_default().to_ascii_lowercase();
    level.contains("internal compiler error") || words.contains("internal compiler error")
}

fn compiler_messages(workspace: &Workspace, output: &str, complaint: &str) -> Result<Vec<Value>, Silence> {
    let rows: Vec<Value> = output.lines().filter(|line| line.starts_with('{')).filter_map(|line| serde_json::from_str(line).ok()).collect();
    let has_built = rows.iter().any(|row| row["reason"] == "build-finished" && row["success"] == true);
    let messages: Vec<Value> = rows.into_iter().filter(|row| row["reason"] == "compiler-message").map(|mut row| row["message"].take()).collect();
    let words_of = |message: &Value| message["message"].as_str().unwrap_or_default().to_owned();
    if let Some(unknown) = messages.iter().find(|message| message["code"]["code"] == "unknown_lints") {
        return Err(Silence::CannotJudge(format!("this toolchain is too old, {}", words_of(unknown))));
    }
    if has_built {
        return Ok(messages);
    }
    if let Some(ice) = messages.iter().find(|message| is_internal_compiler_error(message)) {
        return Err(Silence::Fatal(words_of(ice)));
    }
    if is_a_crash(complaint) {
        return Err(Silence::Fatal(first_words_of(complaint)));
    }
    if let Some(((file_name, line), message)) = messages.iter().filter(|message| message["level"] == "error").find_map(|message| Some((place_of(message)?, words_of(message)))) {
        return Err(Silence::CannotJudge(format!("does not compile, {}:{line} {message}", workspace.root.join(file_name).display())));
    }
    if is_a_crate_build_failure(complaint) {
        return Err(Silence::CannotJudge(first_words_of(complaint)));
    }
    Err(Silence::Crashed(first_words_of(complaint)))
}

fn findings_in(request: &Request, lints: &[String], workspace: &Workspace, messages: &[Value]) -> Vec<Finding> {
    let mut seen = HashSet::new();
    let found = messages.iter().filter_map(|message| {
        let code = message["code"]["code"].as_str().filter(|code| lints.iter().any(|lint| lint == code))?;
        let (file_name, line) = place_of(message)?;
        let path = workspace.root.join(file_name).strip_prefix(request.root).ok()?.to_str()?.to_owned();
        let is_news = seen.insert((code, path.clone(), message["spans"].to_string()));
        let is_allowed = code == LINT_ALLOWED_IN_TESTS && is_test_file(&path);
        let words = message["message"].as_str().unwrap_or_default();
        (is_news && !is_allowed).then(|| Finding { linter: Linter::Clippy, code: code.to_owned(), path, line, offset: None, outer_offset: None, message: words.to_owned() })
    });
    found.collect()
}

fn judged_workspace(request: &Request, bench: &Bench, lints: &[String], workspace: &Workspace) -> Result<Vec<Finding>, Silence> {
    let mut command = cargo(&workspace.root)?;
    command.env("CLIPPY_CONF_DIR", request.config_folder).env("CARGO_TARGET_DIR", &workspace.build_folder);
    command.args(["clippy", "--offline", "--quiet", "--no-deps", "--all-targets", "--keep-going", "--message-format=json"]);
    command.args(workspace.crate_names.iter().flat_map(|crate_name| ["-p", crate_name]));
    command.args(["--", "--cap-lints", "warn"]).args(lints.iter().flat_map(|lint| ["--force-warn", lint]));
    let running = bench.start(Linter::Clippy, command)?;
    let complaint_path = running.complaint_path().to_owned();
    let output = running.answer().map_err(build_failure_as_note)?;
    let complaint = std::fs::read_to_string(complaint_path).unwrap_or_default();
    compiler_messages(workspace, &output, &complaint).map(|messages| findings_in(request, lints, workspace, &messages))
}

fn dependency_files_under(folder: &Path) -> Vec<PathBuf> {
    let mut folders = vec![folder.to_owned()];
    let mut dependency_files = Vec::new();
    while let Some(open) = folders.pop() {
        for entry in open.read_dir().into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
                continue;
            }
            if entry.path().extension().is_some_and(|extension| extension == "d") {
                dependency_files.push(entry.path());
            }
        }
    }
    dependency_files
}

fn sources_read_in(request: &Request, workspace: &Workspace) -> HashSet<String> {
    let contents = dependency_files_under(&workspace.build_folder).into_iter().filter_map(|dependency_file| std::fs::read_to_string(dependency_file).ok());
    let judged: Vec<String> = contents.filter(|dependencies| dependencies.contains(JUDGED_BY_CLIPPY)).collect();
    let sources = judged.iter().flat_map(|dependencies| dependencies.lines()).filter_map(|line| line.strip_suffix(':').filter(|target| extension_of(target).as_deref() == Some("rs")));
    let relative = |source: &str| workspace.root.join(source.replace("\\ ", " ")).strip_prefix(request.root).ok()?.to_str().map(str::to_owned);
    sources.filter_map(relative).collect()
}

pub fn judge(request: &Request, bench: &Bench, files: &[String], answer: &mut Answer) {
    if files.is_empty() {
        return;
    }
    let Some(lints) = &request.rule_data.clippy_lints else {
        answer.note(request, Linter::Clippy, None, LEFT_OUT);
        return;
    };
    if let Err(silence) = installed_clippy(request, bench) {
        return answer.keep_silence(request, Linter::Clippy, None, silence);
    }
    let workspaces = workspaces_of(request, bench, files, answer);
    for workspace in &workspaces {
        match judged_workspace(request, bench, lints, workspace) {
            Ok(findings) => answer.findings.extend(findings),
            Err(silence) => answer.keep_silence(request, Linter::Clippy, Some(&workspace.path), silence),
        }
    }
    let unjudged_folders: Vec<String> = answer.notes.iter().filter(|note| note.linter == Linter::Clippy).filter_map(|note| note.path().map(str::to_owned)).collect();
    let read_sources: HashSet<String> = workspaces.iter().flat_map(|workspace| sources_read_in(request, workspace)).collect();
    let is_explained = |file_path: &str| read_sources.contains(file_path) || unjudged_folders.iter().any(|folder| is_under(file_path, folder));
    let rust_sources = files.iter().filter(|file_path| extension_of(file_path).as_deref() == Some("rs"));
    for unread in rust_sources.filter(|file_path| request.root.join(file_path).is_file() && !is_explained(file_path)) {
        answer.note(request, Linter::Clippy, Some(unread), &format!("Clippy never read {unread}: it is outside the default build, or the Cargo config switches Clippy off"));
    }
}
