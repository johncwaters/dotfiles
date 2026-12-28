use std::env::{split_paths, var_os};
use std::path::{Path, PathBuf};

const GLOBAL_PACKAGE_FOLDERS: [&str; 2] = ["/usr/local/lib/node_modules", "/usr/lib/node_modules"];
const OXLINT_SCRIPT: &str = "oxlint/bin/oxlint";
const TYPE_CHECKER_SCRIPT: &str = "oxlint-tsgolint/bin/tsgolint.js";
const BIOME_SCRIPT: &str = "@biomejs/biome/bin/biome";

fn home() -> PathBuf {
    var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn mise_install_of(tool: &str) -> PathBuf {
    let from_data_home = || var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from).join("mise");
    var_os("MISE_DATA_DIR").map_or_else(from_data_home, PathBuf::from).join("installs").join(tool).join("latest")
}

fn from_mise_tool(mise_tool: &str, binary_name: &str) -> Option<PathBuf> {
    let install = mise_install_of(mise_tool);
    let release_folders = install.read_dir().into_iter().flatten().flatten().map(|entry| entry.path());
    let folders = [install.clone(), install.join(".mise-bins"), install.join("bin")].into_iter().chain(release_folders);
    folders.map(|folder| folder.join(binary_name)).find(|program| program.is_file() && !is_a_mise_shim(program))
}

fn from_mise(tool: &str) -> Option<PathBuf> {
    from_mise_tool(tool, tool)
}

fn every_program_on_the_path(program_name: &str) -> Vec<PathBuf> {
    let search_path = var_os("PATH").unwrap_or_default();
    split_paths(&search_path).filter(|folder| folder.is_absolute()).map(|folder| folder.join(program_name)).filter(|program| program.is_file()).collect()
}

fn on_the_path(program_name: &str) -> Option<PathBuf> {
    every_program_on_the_path(program_name).into_iter().next()
}

fn is_a_mise_shim(program: &Path) -> bool {
    program.canonicalize().is_ok_and(|real_path| real_path.ends_with("mise"))
}

pub fn program(tool: &str) -> Option<PathBuf> {
    from_mise(tool).or_else(|| on_the_path(tool))
}

pub fn program_without_a_shim(tool: &str) -> Option<PathBuf> {
    from_mise(tool).or_else(|| every_program_on_the_path(tool).into_iter().find(|program| !is_a_mise_shim(program)))
}

pub fn is_a_mise_shim_dir(folder: &Path) -> bool {
    ["cargo", "cargo-clippy", "rustc"].into_iter().any(|tool| is_a_mise_shim(&folder.join(tool)))
}

pub fn cargo_program() -> Option<PathBuf> {
    let from_cargo_home = || {
        let cargo_home =
            var_os("CARGO_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute()).or_else(|| Some(home()).filter(|folder| folder.is_absolute()).map(|folder| folder.join(".cargo")))?;
        Some(cargo_home.join("bin/cargo")).filter(|program| program.is_file() && !is_a_mise_shim(program))
    };
    from_mise_tool("rust", "cargo").or_else(from_cargo_home).or_else(|| program_without_a_shim("cargo"))
}

fn is_in_venv(program: &Path) -> bool {
    let has_venv_config = |folder: &Path| folder.join("pyvenv.cfg").exists();
    program.parent().is_some_and(|bin| has_venv_config(bin) || bin.parent().is_some_and(has_venv_config))
}

fn mise_python3() -> Option<PathBuf> {
    let install = mise_install_of("python");
    let release_folders = install.read_dir().into_iter().flatten().flatten().map(|entry| entry.path());
    let folders = [install.join(".mise-bins"), install.join("bin")].into_iter().chain(release_folders);
    folders.map(|folder| folder.join("python3")).find(|program| program.is_file() && !is_a_mise_shim(program) && !is_in_venv(program))
}

pub fn python() -> Option<PathBuf> {
    var_os("PYTHON_BIN").map(PathBuf::from).filter(|chosen| chosen.is_file()).or_else(|| on_the_path("python3"))
}

pub fn system_python() -> Option<PathBuf> {
    let explicit = var_os("PYTHON_BIN").map(PathBuf::from).filter(|chosen| chosen.is_file() && !is_a_mise_shim(chosen) && !is_in_venv(chosen));
    explicit.or_else(mise_python3).or_else(|| every_program_on_the_path("python3").into_iter().find(|program| !is_a_mise_shim(program) && !is_in_venv(program)))
}

fn package_folders(node: &Path, mise_tool: &str) -> Vec<PathBuf> {
    let beside_node = node.canonicalize().ok().and_then(|real_path| Some(real_path.parent()?.parent()?.join("lib/node_modules")));
    let install = mise_install_of(mise_tool);
    let prefix = var_os("npm_config_prefix").map(|folder| PathBuf::from(folder).join("lib/node_modules"));
    let folders = [Some(install.join("node_modules")), Some(install.join("lib/node_modules")), beside_node, prefix, Some(home().join(".npm-global/lib/node_modules"))];
    folders.into_iter().flatten().chain(GLOBAL_PACKAGE_FOLDERS.map(PathBuf::from)).collect()
}

fn packaged_script(node: &Path, mise_tool: &str, script: &str) -> Option<PathBuf> {
    package_folders(node, mise_tool).into_iter().map(|folder| folder.join(script)).find(|candidate| candidate.is_file())
}

pub fn oxlint_script(node: &Path) -> Option<PathBuf> {
    let on_the_search_path = || on_the_path("oxlint")?.canonicalize().ok().filter(|script| script.ends_with(OXLINT_SCRIPT));
    packaged_script(node, "npm-oxlint", OXLINT_SCRIPT).or_else(on_the_search_path)
}

pub fn type_checker_script(node: &Path) -> Option<PathBuf> {
    let beside_oxlint = || Some(oxlint_script(node)?.ancestors().nth(3)?.join(TYPE_CHECKER_SCRIPT)).filter(|script| script.is_file());
    packaged_script(node, "npm-oxlint-tsgolint", TYPE_CHECKER_SCRIPT).or_else(beside_oxlint)
}

pub fn biome_program() -> Option<(PathBuf, Option<PathBuf>)> {
    let chosen = || var_os("BIOME_BIN").map(PathBuf::from).filter(|biome| biome.is_file()).map(|biome| (biome, None));
    let packaged = || {
        let node = program("node")?;
        let script = packaged_script(&node, "npm-biomejs-biome", BIOME_SCRIPT)?;
        Some((node, Some(script)))
    };
    chosen().or_else(packaged).or_else(|| Some((on_the_path("biome")?, None)))
}
