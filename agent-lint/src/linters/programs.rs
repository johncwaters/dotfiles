use std::env::{split_paths, var_os};
use std::path::{Path, PathBuf};

const GLOBAL_PACKAGE_FOLDERS: [&str; 2] = ["/usr/local/lib/node_modules", "/usr/lib/node_modules"];

fn home() -> PathBuf {
    var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn mise_install_of(tool: &str) -> PathBuf {
    let from_data_home = || var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from).join("mise");
    var_os("MISE_DATA_DIR").map_or_else(from_data_home, PathBuf::from).join("installs").join(tool).join("latest")
}

fn from_mise(tool: &str) -> Option<PathBuf> {
    let install = mise_install_of(tool);
    let release_folders = install.read_dir().into_iter().flatten().flatten().map(|entry| entry.path());
    let folders = [install.join(".mise-bins"), install.join("bin")].into_iter().chain(release_folders);
    folders.map(|folder| folder.join(tool)).find(|program| program.is_file())
}

fn on_the_path(program_name: &str) -> Option<PathBuf> {
    let search_path = var_os("PATH")?;
    split_paths(&search_path).filter(|folder| folder.is_absolute()).map(|folder| folder.join(program_name)).find(|program| program.is_file())
}

pub fn program(tool: &str) -> Option<PathBuf> {
    from_mise(tool).or_else(|| on_the_path(tool))
}

pub fn python() -> Option<PathBuf> {
    var_os("PYTHON_BIN").map(PathBuf::from).filter(|chosen| chosen.is_file()).or_else(|| on_the_path("python3"))
}

fn package_folders(node: &Path) -> Vec<PathBuf> {
    let beside_node = node.canonicalize().ok().and_then(|real_path| Some(real_path.parent()?.parent()?.join("lib/node_modules")));
    let install = mise_install_of("npm-oxlint");
    let prefix = var_os("npm_config_prefix").map(|folder| PathBuf::from(folder).join("lib/node_modules"));
    let folders = [Some(install.join("node_modules")), Some(install.join("lib/node_modules")), beside_node, prefix, Some(home().join(".npm-global/lib/node_modules"))];
    folders.into_iter().flatten().chain(GLOBAL_PACKAGE_FOLDERS.map(PathBuf::from)).collect()
}

pub fn oxlint_script(node: &Path) -> Option<PathBuf> {
    let installed = package_folders(node).into_iter().map(|folder| folder.join("oxlint/bin/oxlint")).find(|script| script.is_file());
    installed.or_else(|| on_the_path("oxlint")?.canonicalize().ok().filter(|script| script.ends_with("oxlint/bin/oxlint")))
}
