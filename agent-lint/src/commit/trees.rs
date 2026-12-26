use crate::judge::{FileChange, MAX_JUDGED_BYTES};
use crate::memory::uncapped;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const REGULAR_FILE_MODES: [&str; 2] = ["100644", "100755"];
const SAFE_SETTINGS: [&str; 6] = ["-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "safe.bareRepository=explicit"];

pub struct ChangedFile {
    pub file_path: String,
    blobs: [Option<String>; 2],
}

fn started_git(repository: &Path, git_arguments: &[&str]) -> Result<Child, String> {
    let mut command = Command::new("git");
    command.current_dir(repository).env("GIT_NO_LAZY_FETCH", "1").args(SAFE_SETTINGS).args(git_arguments);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    uncapped(|| command.spawn()).map_err(|failure| format!("git did not start: {failure}"))
}

fn changed_file(header: &str, file_path: &str) -> Option<ChangedFile> {
    let fields: Vec<&str> = header.trim_start_matches(':').split(' ').collect();
    let [before_mode, after_mode, before_blob, after_blob, ..] = fields.as_slice() else {
        return None;
    };
    let blob_of = |mode: &str, blob: &str| REGULAR_FILE_MODES.contains(&mode).then(|| blob.to_owned());
    Some(ChangedFile { file_path: file_path.to_owned(), blobs: [blob_of(before_mode, before_blob), blob_of(after_mode, after_blob)] })
}

pub fn changed_files(repository: &Path, base_tree: &str, head_tree: &str) -> Result<Vec<ChangedFile>, String> {
    let diff = started_git(repository, &["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", base_tree, head_tree, "--"])?;
    let listing = diff.wait_with_output().map_err(|failure| format!("git diff-tree was lost: {failure}"))?;
    if !listing.status.success() {
        return Err(format!("git diff-tree failed: {}", String::from_utf8_lossy(&listing.stderr).trim()));
    }
    let listed = String::from_utf8_lossy(&listing.stdout).into_owned();
    let fields: Vec<&str> = listed.split_terminator('\0').collect();
    Ok(fields.as_chunks::<2>().0.iter().filter_map(|[header, file_path]| changed_file(header, file_path)).collect())
}

pub struct Blobs {
    git: Child,
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
}

fn cut_short(failure: &std::io::Error) -> String {
    format!("git cat-file was cut short: {failure}")
}

impl Blobs {
    pub fn open(repository: &Path) -> Result<Self, String> {
        let mut git = started_git(repository, &["cat-file", "--batch"])?;
        let (Some(requests), Some(output)) = (git.stdin.take(), git.stdout.take()) else {
            return Err("git cat-file has no pipes".to_owned());
        };
        Ok(Self { git, requests, answers: BufReader::new(output) })
    }

    fn announced_size(&mut self, blob: &str) -> Result<usize, String> {
        let mut header = String::new();
        writeln!(self.requests, "{blob}").and_then(|()| self.answers.read_line(&mut header)).map_err(|failure| cut_short(&failure))?;
        let size = header.trim_end().rsplit(' ').next().and_then(|field| field.parse().ok());
        size.ok_or_else(|| format!("git cat-file answered `{}`", header.trim_end()))
    }

    fn judged_text(&mut self, blob: Option<&str>) -> Result<Option<String>, String> {
        let Some(oid) = blob else {
            return Ok(Some(String::new()));
        };
        let size = self.announced_size(oid)?;
        let mut announced = self.answers.by_ref().take(size as u64 + 1);
        if size > MAX_JUDGED_BYTES {
            std::io::copy(&mut announced, &mut std::io::sink()).map_err(|failure| cut_short(&failure))?;
            return Ok(None);
        }
        let mut content = Vec::with_capacity(size + 1);
        let read_size = announced.read_to_end(&mut content).map_err(|failure| cut_short(&failure))?;
        if read_size <= size {
            return Err(format!("git cat-file sent {read_size} of {size} bytes"));
        }
        content.truncate(size);
        Ok(Some(String::from_utf8_lossy(&content).into_owned()))
    }

    pub fn change_of(&mut self, changed: &ChangedFile) -> Result<Option<FileChange>, String> {
        let [before, after] = [self.judged_text(changed.blobs[0].as_deref())?, self.judged_text(changed.blobs[1].as_deref())?];
        let both = before.zip(after);
        Ok(both.map(|(old_text, new_text)| FileChange::whole(changed.file_path.clone(), old_text, new_text)))
    }

    pub fn close(self) -> Result<(), String> {
        let Self { mut git, requests, answers } = self;
        drop((requests, answers));
        let status = git.wait().map_err(|failure| format!("git cat-file was lost: {failure}"))?;
        if status.success() { Ok(()) } else { Err("git cat-file failed".to_owned()) }
    }
}
