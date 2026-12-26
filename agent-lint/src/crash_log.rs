use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::PathBuf;

pub fn path() -> Option<PathBuf> {
    let from_home = || std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"));
    let state = std::env::var_os("XDG_STATE_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from).or_else(from_home)?;
    Some(state.join("agent-lint/crashes.tsv"))
}

fn record(crash: &PanicHookInfo) -> Option<()> {
    let log_path = path()?;
    create_dir_all(log_path.parent()?).ok()?;
    let place = crash.location().map(ToString::to_string).unwrap_or_default();
    let message = crash.payload_as_str().unwrap_or("no message").replace(['\t', '\n'], " ");
    let mut log = OpenOptions::new().create(true).append(true).open(log_path).ok()?;
    writeln!(log, "{}\t{place}\t{message}", crate::build::SOURCE_HASH).ok()
}

pub fn record_every_crash() {
    std::panic::set_hook(Box::new(|crash| {
        if record(crash).is_none() {
            eprintln!("agent-lint crashed and could not write its crash log: {crash}");
        }
    }));
}

pub fn crashes_of_this_build() -> Vec<String> {
    let recorded = path().and_then(|log_path| std::fs::read_to_string(log_path).ok()).unwrap_or_default();
    recorded.lines().filter_map(|line| line.strip_prefix(crate::build::SOURCE_HASH)).map(|crash| crash.trim().replace('\t', ": ")).collect()
}
