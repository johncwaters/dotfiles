use std::path::Path;
use std::process::Command;

pub const SOURCE_HASH: &str = match option_env!("AGENT_LINT_SOURCE_HASH") {
    Some(source_hash) => source_hash,
    None => "unversioned",
};
const SOURCE_NOTE: &str = "source";

fn source_folder() -> Option<String> {
    let binary = std::env::current_exe().and_then(std::fs::canonicalize).ok()?;
    let noted = std::fs::read_to_string(binary.with_file_name(SOURCE_NOTE)).ok()?;
    Some(noted.trim().to_owned())
}

pub fn staleness() -> Option<String> {
    let Some(folder) = source_folder() else {
        return Some("this build was never installed, so no source folder is known for it".to_owned());
    };
    let hashed = Command::new("bash").arg(Path::new(&folder).join("source-hash.sh")).output().ok().filter(|run| run.status.success());
    let Some(current_hash) = hashed.map(|run| String::from_utf8_lossy(&run.stdout).trim().to_owned()) else {
        return Some(format!("the source in {folder} could not be read"));
    };
    (current_hash != SOURCE_HASH).then(|| format!("the installed build is older or newer than the source; run bash {folder}/install.sh"))
}
