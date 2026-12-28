use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BRANCH: &str = "if (ready) { start(); } else { stop(); }\n";

fn program() -> String {
    std::env::var("AGENT_LINT_BINARY").unwrap_or_else(|_| env!("CARGO_BIN_EXE_agent-lint").to_owned())
}

fn git(repository: &Path, git_arguments: &[&str]) -> String {
    let output = Command::new("git").current_dir(repository).args(git_arguments).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn empty_repository(name: &str) -> PathBuf {
    let repository = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "--quiet"]);
    repository
}

fn tree_of(repository: &Path, files: &[(&str, &str)]) -> String {
    git(repository, &["read-tree", "--empty"]);
    for (file_path, content) in files {
        let full = repository.join(file_path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&full, content).unwrap();
        git(repository, &["add", "--", file_path]);
    }
    git(repository, &["write-tree"])
}

fn judged(repository: &Path, base_tree: &str, head_tree: &str) -> Output {
    Command::new(program())
        .current_dir(repository)
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .args(["commit", "--base", base_tree, "--head", head_tree, "--json"])
        .output()
        .unwrap()
}

fn judged_whole(repository: &Path, base_tree: &str, head_tree: &str, environment: &[(&str, &str)]) -> Output {
    let mut command = Command::new(program());
    command.env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())));
    command.current_dir(repository).args(["commit", "--base", base_tree, "--head", head_tree, "--whole", ".", "--json"]);
    for (name, value) in environment {
        command.env(name, value);
    }
    command.output().unwrap()
}

#[test]
fn a_commit_that_adds_an_else_is_refused_and_one_that_moves_it_to_another_file_is_not() {
    let repository = empty_repository("moved");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("old.ts", BRANCH)]);
    let grown_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("old.ts", BRANCH)]);
    let moved_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("old.ts", "start();\n")]);
    let refused = judged(&repository, &base_tree, &grown_tree);
    assert_eq!(refused.status.code(), Some(1));
    let verdict: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(verdict["refusals"][0]["files"], serde_json::json!(["deck.ts"]));
    assert!(verdict["refusals"][0]["text"].as_str().unwrap().starts_with("ERROR: no-else refused this commit for deck.ts.\nWhy: it adds 1 else branch;"));
    let passed = judged(&repository, &base_tree, &moved_tree);
    assert_eq!(passed.status.code(), Some(0));
    assert_eq!(serde_json::from_slice::<Value>(&passed.stdout).unwrap()["refusals"], serde_json::json!([]));
}

#[test]
fn a_comment_moved_to_another_file_passes_and_one_put_in_the_place_of_another_is_refused() {
    let repository = empty_repository("comments");
    let base_tree = tree_of(&repository, &[("deck.ts", "// the port opens late\nstart();\n"), ("table.ts", "stop();\n")]);
    let moved_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("table.ts", "stop(); // the port opens late\n")]);
    let swapped_tree = tree_of(&repository, &[("deck.ts", "start();\n"), ("table.ts", "// the table closes early\nstop();\n")]);
    assert_eq!(judged(&repository, &base_tree, &moved_tree).status.code(), Some(0));
    let verdict: Value = serde_json::from_slice(&judged(&repository, &base_tree, &swapped_tree).stdout).unwrap();
    assert_eq!(verdict["refusals"][0]["files"], serde_json::json!(["table.ts"]));
    assert_eq!(verdict["refusals"][0]["lines"], serde_json::json!(["// the table closes early"]));
}

#[test]
fn a_file_that_costs_too_much_to_read_stops_the_commit_that_adds_it_and_not_the_one_that_mends_it() {
    let repository = empty_repository("costly");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n")]);
    let tangled = "a<".repeat(500_000);
    let unending = format!("\"\"\"{}", "\\a".repeat(500_000));
    let head_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("tangled.ts", &tangled), ("unending.kt", &unending)]);
    let stopped = judged(&repository, &base_tree, &head_tree);
    assert_eq!(stopped.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&stopped.stderr).trim(), "ERROR: agent-lint could not judge this commit: tangled.ts: it cannot be parsed: it is broken, or takes too much time or memory");
    let mended_tree = tree_of(&repository, &[("deck.ts", BRANCH), ("tangled.ts", "start();\n"), ("unending.kt", &unending)]);
    let refused = judged(&repository, &head_tree, &mended_tree);
    assert_eq!(refused.status.code(), Some(0), "{}", String::from_utf8_lossy(&refused.stderr));
    let verdict: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(verdict["unjudged"], serde_json::json!(["tangled.ts: its earlier version cannot be parsed, so nothing shows what this change adds"]));
}

#[test]
fn a_commit_that_cannot_be_read_is_an_error_and_never_a_pass() {
    let repository = empty_repository("unreadable");
    let base_tree = tree_of(&repository, &[("deck.ts", "start();\n")]);
    let unreadable = judged(&repository, &base_tree, "0123456789012345678901234567890123456789");
    assert_eq!(unreadable.status.code(), Some(2));
    assert!(unreadable.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unreadable.stderr).starts_with("ERROR: agent-lint could not judge this commit"));
}

#[test]
fn clean_repository_edge_cases_pass_with_notes_instead_of_crashing() {
    let file_to_folder = empty_repository("file-to-folder");
    let base_tree = tree_of(&file_to_folder, &[("mod.py", "count: int = 1\n")]);
    std::fs::remove_file(file_to_folder.join("mod.py")).unwrap();
    let head_tree = tree_of(&file_to_folder, &[("mod.py/sub.py", "count: int = 2\n")]);
    assert_eq!(judged_whole(&file_to_folder, &base_tree, &head_tree, &[]).status.code(), Some(0));

    let ignore_folder = empty_repository("ignore-folder");
    let base_ignore = tree_of(&ignore_folder, &[("app.py", "count: int = 1\n")]);
    let head_ignore = tree_of(&ignore_folder, &[("app.py", "count: int = 2\n"), (".eslintignore/keep", "")]);
    assert_eq!(judged_whole(&ignore_folder, &base_ignore, &head_ignore, &[]).status.code(), Some(0));

    let latin_repo = empty_repository("latin-py");
    let base_latin = tree_of(&latin_repo, &[("app.py", "count: int = 1\n")]);
    git(&latin_repo, &["read-tree", "--empty"]);
    std::fs::write(latin_repo.join("app.py"), "count: int = 2\n").unwrap();
    std::fs::write(latin_repo.join("latin.py"), b"# -*- coding: latin-1 -*-\nLABEL: str = \"caf\xe9\"\n").unwrap();
    git(&latin_repo, &["add", "--all"]);
    let head_latin = git(&latin_repo, &["write-tree"]);
    let latin_output = judged_whole(&latin_repo, &base_latin, &head_latin, &[]);
    assert_eq!(latin_output.status.code(), Some(0), "{}", String::from_utf8_lossy(&latin_output.stdout));
    let latin_verdict: Value = serde_json::from_slice(&latin_output.stdout).unwrap();
    assert!(!latin_verdict["unjudged"].as_array().unwrap().is_empty());
}

#[test]
fn scoped_tsconfig_formatter_biome_and_manifests_still_judge_the_repository() {
    let sub_config = empty_repository("sub-tsconfig");
    let valid_tsconfig = r#"{"compilerOptions":{"strict":true,"module":"nodenext"}}"#;
    let outdated_tsconfig = r#"{"compilerOptions":{"module":"commonjs","moduleResolution":"node"}}"#;
    let base_sub = tree_of(&sub_config, &[("tsconfig.json", valid_tsconfig), ("app.ts", "export const count = 1;\n")]);
    let head_sub = tree_of(
        &sub_config,
        &[
            ("tsconfig.json", valid_tsconfig),
            ("sub/tsconfig.json", outdated_tsconfig),
            ("sub/item.ts", "export const subValue = 1;\n"),
            ("app.ts", "async function save(): Promise<void> {}\nexport function run(): void {\n  void save();\n}\n"),
        ],
    );
    let sub_output = judged_whole(&sub_config, &base_sub, &head_sub, &[]);
    assert_eq!(sub_output.status.code(), Some(1), "{}", String::from_utf8_lossy(&sub_output.stdout));

    let formatter_biome = empty_repository("formatter-biome");
    let fmt_only = r#"{"formatter":{"enabled":true},"linter":{"enabled":false}}"#;
    let base_fmt = tree_of(&formatter_biome, &[("biome.json", fmt_only), ("app.ts", "export const count = 1;\n")]);
    let head_fmt = tree_of(&formatter_biome, &[("biome.json", fmt_only), ("app.ts", "export const isSame = (left: number): boolean => typeof left === \"strnig\";\n")]);
    assert_eq!(judged_whole(&formatter_biome, &base_fmt, &head_fmt, &[]).status.code(), Some(1));

    let jsonc_repo = empty_repository("jsonc-apostrophe");
    let jsonc = "{\n  \"extends\": [\n    // don't drop this\n    \"./biome.shared.json\"\n  ]\n}\n";
    let base_jsonc = tree_of(&jsonc_repo, &[("biome.jsonc", jsonc), ("biome.shared.json", "{}"), ("app.ts", "export const count = 1;\n")]);
    let head_jsonc = tree_of(
        &jsonc_repo,
        &[
            ("biome.jsonc", jsonc),
            ("biome.shared.json", r#"{"linter":{"rules":{"suspicious":{"noDoubleEquals":"off"}}}}"#),
            ("app.ts", "export const isSame = (left: number, right: number): boolean => left == right;\n"),
        ],
    );
    assert_eq!(judged_whole(&jsonc_repo, &base_jsonc, &head_jsonc, &[]).status.code(), Some(1));

    let tsconfig_only = empty_repository("tsconfig-only");
    let sync_paths = r#"{"compilerOptions":{"strict":true,"module":"esnext","moduleResolution":"bundler","paths":{"@/*":["./safe/*"]}}}"#;
    let async_paths = r#"{"compilerOptions":{"strict":true,"module":"esnext","moduleResolution":"bundler","paths":{"@/*":["./async_ver/*"]}}}"#;
    let base_paths = tree_of(
        &tsconfig_only,
        &[
            ("tsconfig.json", sync_paths),
            ("safe/save.ts", "export function save(): void {}\n"),
            ("async_ver/save.ts", "export async function save(): Promise<void> {}\n"),
            ("caller.ts", "import { save } from \"@/save\";\nsave();\n"),
        ],
    );
    let head_paths = tree_of(
        &tsconfig_only,
        &[
            ("tsconfig.json", async_paths),
            ("safe/save.ts", "export function save(): void {}\n"),
            ("async_ver/save.ts", "export async function save(): Promise<void> {}\n"),
            ("caller.ts", "import { save } from \"@/save\";\nsave();\n"),
        ],
    );
    assert_eq!(judged_whole(&tsconfig_only, &base_paths, &head_paths, &[]).status.code(), Some(1));

    let missing_pkg = empty_repository("missing-pkg-note");
    let package_json = r#"{"name":"demo","devDependencies":{"not-installed-placeholder":"1.0.0"}}"#;
    let base_pkg = tree_of(&missing_pkg, &[("tsconfig.json", valid_tsconfig), ("package.json", package_json), ("leak.ts", "export const count = 1;\n")]);
    let head_pkg =
        tree_of(&missing_pkg, &[("tsconfig.json", valid_tsconfig), ("package.json", package_json), ("leak.ts", "const parsed = JSON.parse(\"{}\");\nexport const title: string = parsed.title;\n")]);
    let pkg_output = judged_whole(&missing_pkg, &base_pkg, &head_pkg, &[]);
    assert_eq!(pkg_output.status.code(), Some(0));
    let pkg_verdict: Value = serde_json::from_slice(&pkg_output.stdout).unwrap();
    assert!(!pkg_verdict["unjudged"].as_array().unwrap().is_empty());
}

#[test]
fn external_environment_and_signalled_linters_cannot_hide_problems() {
    let repo = empty_repository("external-env");
    let other_repo = empty_repository("other-env");
    let _ = tree_of(&other_repo, &[("app.ts", "export const ok = 1;\n")]);
    let base_tree = tree_of(&repo, &[("app.py", "count: int = 1\n"), ("app.ts", "export const ok = 1;\n")]);
    let head_tree = tree_of(&repo, &[("app.py", "count: int = \"wrong\"\n"), ("app.ts", BRANCH)]);
    let outside = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("outside-cfg-{}", std::process::id()));
    std::fs::create_dir_all(outside.join("ty")).unwrap();
    let loose_ty = outside.join("ty/ty.toml");
    std::fs::write(&loose_ty, "[rules]\nall = \"ignore\"\n").unwrap();
    let other_git_dir = other_repo.join(".git");
    let env_pairs = [("TY_CONFIG_FILE", loose_ty.to_str().unwrap()), ("XDG_CONFIG_HOME", outside.to_str().unwrap()), ("GIT_DIR", other_git_dir.to_str().unwrap())];
    let judged_output = judged_whole(&repo, &base_tree, &head_tree, &env_pairs);
    assert_eq!(judged_output.status.code(), Some(1), "{}", String::from_utf8_lossy(&judged_output.stderr));
    let verdict: Value = serde_json::from_slice(&judged_output.stdout).unwrap();
    let rules: Vec<&str> = verdict["refusals"].as_array().unwrap().iter().filter_map(|row| row["rule"].as_str()).collect();
    assert!(rules.contains(&"no-type-errors") && rules.contains(&"no-else"), "{verdict}");

    let signal_repo = empty_repository("signal-biome");
    let base_sig = tree_of(&signal_repo, &[("biome.json", "{}"), ("app.ts", "export const ok = 1;\n")]);
    let head_sig = tree_of(&signal_repo, &[("biome.json", "{}"), ("app.ts", "export const isSame = (left: number, right: number): boolean => left == right;\n")]);
    let crashing_biome = outside.join("segfault-biome.sh");
    std::fs::write(&crashing_biome, "#!/bin/sh\necho '{\"diagnostics\":[]}'\nkill -SEGV $$\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&crashing_biome, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let sig_output = judged_whole(&signal_repo, &base_sig, &head_sig, &[("BIOME_BIN", crashing_biome.to_str().unwrap())]);
    assert_eq!(sig_output.status.code(), Some(2), "{}", String::from_utf8_lossy(&sig_output.stdout));
}

#[test]
fn cr_endings_oversized_length_and_symlinks_are_judged_at_commit() {
    let repo = empty_repository("cheap-ones");
    let base_tree = tree_of(&repo, &[("seed.ts", "export const seed = 1;\n")]);
    let cr_file: String = (0..600).map(|number| format!("export const line{number} = {number};\r")).collect();
    let head_cr = tree_of(&repo, &[("seed.ts", "export const seed = 1;\n"), ("long.ts", &cr_file)]);
    assert_eq!(judged(&repo, &base_tree, &head_cr).status.code(), Some(1));

    let big_file = format!("orders: list[int] = []\n{}", "orders.append(1)  \n".repeat(60_000));
    let head_big = tree_of(&repo, &[("seed.ts", "export const seed = 1;\n"), ("orders.py", &big_file)]);
    let big_output = judged(&repo, &base_tree, &head_big);
    assert_eq!(big_output.status.code(), Some(1));
    let big_verdict: Value = serde_json::from_slice(&big_output.stdout).unwrap();
    assert_eq!(big_verdict["refusals"][0]["rule"], "max-file-lines");

    let link_repo = empty_repository("symlink-commit");
    let base_link = tree_of(&link_repo, &[("seed.ts", "export const seed = 1;\n")]);
    git(&link_repo, &["read-tree", "--empty"]);
    std::fs::write(link_repo.join("seed.ts"), "export const seed = 1;\n").unwrap();
    std::fs::write(link_repo.join("notes.txt"), BRANCH).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("notes.txt", link_repo.join("app.ts")).unwrap();
    git(&link_repo, &["add", "--all"]);
    let head_link = git(&link_repo, &["write-tree"]);
    let link_output = judged(&link_repo, &base_link, &head_link);
    assert_eq!(link_output.status.code(), Some(1));
    let link_verdict: Value = serde_json::from_slice(&link_output.stdout).unwrap();
    assert_eq!(link_verdict["refusals"][0]["rule"], "no-else");

    let target_repo = empty_repository("symlink-target-edit");
    let base_target = tree_of(&target_repo, &[("realdir/notes.txt", "export const seed = 1;\n")]);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("realdir", target_repo.join("dirlink")).unwrap();
        std::os::unix::fs::symlink("dirlink/notes.txt", target_repo.join("app.ts")).unwrap();
    }
    git(&target_repo, &["add", "--all"]);
    let base_with_link = git(&target_repo, &["write-tree"]);
    std::fs::write(target_repo.join("realdir/notes.txt"), BRANCH).unwrap();
    git(&target_repo, &["add", "--all"]);
    let head_target = git(&target_repo, &["write-tree"]);
    assert_ne!(base_target, base_with_link);
    let target_output = judged(&target_repo, &base_with_link, &head_target);
    assert_eq!(target_output.status.code(), Some(1));
}

#[test]
fn uppercase_scripts_bom_jsonc_and_config_folder_replacements_are_judged() {
    let upper_repo = empty_repository("uppercase-script");
    let valid_tsconfig = r#"{"compilerOptions":{"strict":true}}"#;
    let base_upper = tree_of(&upper_repo, &[("tsconfig.json", valid_tsconfig), ("helper.ts", "export async function save(): Promise<void> {}\n")]);
    let head_upper =
        tree_of(&upper_repo, &[("tsconfig.json", valid_tsconfig), ("helper.ts", "export async function save(): Promise<void> {}\n"), ("BAD.TS", "import { save } from \"./helper\";\nsave();\n")]);
    let upper_output = judged(&upper_repo, &base_upper, &head_upper);
    assert_eq!(upper_output.status.code(), Some(1));
    let upper_verdict: Value = serde_json::from_slice(&upper_output.stdout).unwrap();
    assert_eq!(upper_verdict["refusals"][0]["rule"], "no-lost-promises");

    let bom_repo = empty_repository("bom-jsonc");
    let bom_config = "\u{feff}// formatter only\r{\"linter\":{\"enabled\":false}}\n";
    let base_bom = tree_of(&bom_repo, &[("biome.jsonc", bom_config), ("app.ts", "export const count = 1;\n")]);
    let head_bom = tree_of(&bom_repo, &[("biome.jsonc", bom_config), ("app.ts", "const unused = 1;\nexport const count = 2;\n")]);
    assert_eq!(judged(&bom_repo, &base_bom, &head_bom).status.code(), Some(1));

    let dir_repo = empty_repository("config-to-dir");
    let base_dir = tree_of(&dir_repo, &[("biome.json", "{\"linter\":{\"enabled\":true}}\n")]);
    std::fs::remove_file(dir_repo.join("biome.json")).unwrap();
    let head_dir = tree_of(&dir_repo, &[("biome.json/app.ts", "const unused = 1;\n")]);
    assert_eq!(judged(&dir_repo, &base_dir, &head_dir).status.code(), Some(1));
}

#[cfg(unix)]
#[test]
fn clippy_bypasses_mise_cargo_shim_on_path() {
    use std::os::unix::fs::PermissionsExt;

    let repository = empty_repository("clippy-mise-shim");
    let manifest = "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let base = tree_of(&repository, &[("Cargo.toml", manifest), ("src/lib.rs", "pub fn answer() -> i32 { 42 }\n")]);
    let head = tree_of(&repository, &[("Cargo.toml", manifest), ("src/lib.rs", "pub fn answer(value: Option<i32>) -> i32 { value.unwrap() }\n")]);

    let fake_root = repository.join(".fake-mise");
    let shims = fake_root.join("shims");
    std::fs::create_dir_all(&shims).unwrap();
    let fake_mise = fake_root.join("mise");
    std::fs::write(&fake_mise, "#!/bin/sh\necho 'mise by @jdx – installing 1 tool' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&fake_mise, std::fs::Permissions::from_mode(0o755)).unwrap();
    for tool in ["cargo", "cargo-clippy", "rustc", "sccache"] {
        std::os::unix::fs::symlink(&fake_mise, shims.join(tool)).unwrap();
    }

    let existing_path = std::env::var_os("PATH").unwrap_or_default();
    let poisoned_path = std::env::join_paths(std::iter::once(shims).chain(std::env::split_paths(&existing_path))).unwrap();
    let output = Command::new(program())
        .current_dir(&repository)
        .env("PATH", poisoned_path)
        .env("RUSTC_WRAPPER", "sccache")
        .env("XDG_STATE_HOME", std::env::temp_dir().join(format!("agent-lint-test-{}", std::process::id())))
        .args(["commit", "--base", &base, "--head", &head, "--json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    let verdict: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(verdict["unjudged"].as_array().unwrap().is_empty(), "{verdict}");
    assert!(!verdict["refusals"].as_array().unwrap().is_empty(), "{verdict}");
}
