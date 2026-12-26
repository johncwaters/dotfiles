use crate::git::{git_answer, started_git};
use crate::judge::{FileChange, MAX_JUDGED_BYTES};
use crate::language::extension_of;
use crate::linters::linters_for;
use crate::rules::FileSummary;
use crate::text::{floor_boundary, plain_text};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout};

const REGULAR_FILE_MODES: [&str; 2] = ["100644", "100755"];
const SYMLINK_MODE: &str = "120000";
const MAX_PREFIX_BYTES: usize = 4096;
const MAX_SYMLINK_BYTES: usize = 4096;
const MAX_SYMLINK_HOPS: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    Regular,
    Symlink,
}

#[derive(Clone)]
struct Entry {
    kind: EntryKind,
    blob: String,
}

pub struct ChangedFile {
    pub file_path: String,
    entries: [Option<Entry>; 2],
}

pub enum ChangedContent {
    Small(FileChange),
    Oversized { before: FileSummary, after: FileSummary },
}

enum ReadBlob {
    Small(String),
    Oversized(FileSummary),
}

#[derive(Default)]
struct LineCounter {
    lines: usize,
    has_bytes: bool,
    ended_with_break: bool,
    previous_was_cr: bool,
}

impl LineCounter {
    fn feed(&mut self, chunk: &[u8]) {
        for &byte in chunk {
            self.has_bytes = true;
            match byte {
                b'\r' => {
                    self.lines += 1;
                    self.ended_with_break = true;
                    self.previous_was_cr = true;
                }
                b'\n' => {
                    self.lines += usize::from(!self.previous_was_cr);
                    self.ended_with_break = true;
                    self.previous_was_cr = false;
                }
                _ => {
                    self.ended_with_break = false;
                    self.previous_was_cr = false;
                }
            }
        }
    }

    fn total(self) -> usize {
        self.lines + usize::from(self.has_bytes && !self.ended_with_break)
    }
}

fn entry_of(mode: &str, blob: &str) -> Option<Entry> {
    if REGULAR_FILE_MODES.contains(&mode) {
        return Some(Entry { kind: EntryKind::Regular, blob: blob.to_owned() });
    }
    (mode == SYMLINK_MODE).then(|| Entry { kind: EntryKind::Symlink, blob: blob.to_owned() })
}

fn changed_file(header: &str, file_path: &str) -> Option<ChangedFile> {
    let fields: Vec<&str> = header.trim_start_matches(':').split(' ').collect();
    let [before_mode, after_mode, before_blob, after_blob, ..] = fields.as_slice() else {
        return None;
    };
    Some(ChangedFile { file_path: file_path.to_owned(), entries: [entry_of(before_mode, before_blob), entry_of(after_mode, after_blob)] })
}

fn listed_tree(repository: &Path, tree: &str) -> Result<HashMap<String, Entry>, String> {
    let listed = git_answer(repository, &["ls-tree", "-r", "-z", tree])?;
    let mut entries = HashMap::new();
    for record in listed.split_terminator('\0') {
        let Some((header, file_path)) = record.split_once('\t') else {
            continue;
        };
        let fields: Vec<&str> = header.split(' ').collect();
        let [mode, _, blob] = fields.as_slice() else {
            continue;
        };
        if let Some(entry) = entry_of(mode, blob) {
            entries.insert(file_path.to_owned(), entry);
        }
    }
    Ok(entries)
}

fn is_extensionless_alias(symlink_path: &str, target_path: &str) -> bool {
    extension_of(symlink_path).is_none() && extension_of(target_path).is_some_and(|extension| extension == "rs" || !linters_for(&extension).is_empty())
}

fn step_component(resolved: &mut Vec<String>, part: String) -> Option<bool> {
    if part == "." {
        return Some(false);
    }
    if part == ".." {
        return resolved.pop().map(|_| false);
    }
    resolved.push(part);
    Some(true)
}

fn summary_of(text: &str) -> FileSummary {
    let prefix = text[..floor_boundary(text, MAX_PREFIX_BYTES)].to_owned();
    FileSummary { prefix, lines: plain_text(text).lines().count() }
}

pub struct Blobs {
    repository: PathBuf,
    trees: [String; 2],
    tree_entries: [Option<HashMap<String, Entry>>; 2],
    git: Child,
    requests: ChildStdin,
    answers: BufReader<ChildStdout>,
}

fn cut_short(failure: &std::io::Error) -> String {
    format!("git cat-file was cut short: {failure}")
}

impl Blobs {
    pub fn open(repository: &Path, trees: [&str; 2]) -> Result<Self, String> {
        let mut git = started_git(repository, &["cat-file", "--batch"])?;
        let (Some(requests), Some(output)) = (git.stdin.take(), git.stdout.take()) else {
            return Err("git cat-file has no pipes".to_owned());
        };
        Ok(Self { repository: repository.to_owned(), trees: trees.map(str::to_owned), tree_entries: [None, None], git, requests, answers: BufReader::new(output) })
    }

    fn ensure_tree_entries(&mut self, tree_index: usize) -> Result<(), String> {
        if self.tree_entries[tree_index].is_none() {
            self.tree_entries[tree_index] = Some(listed_tree(&self.repository, &self.trees[tree_index])?);
        }
        Ok(())
    }

    fn entry_in(&self, tree_index: usize, file_path: &str) -> Option<Entry> {
        self.tree_entries[tree_index].as_ref().and_then(|entries| entries.get(file_path)).cloned()
    }

    pub fn changed_files(&mut self) -> Result<Vec<ChangedFile>, String> {
        let listed = git_answer(&self.repository, &["diff-tree", "-r", "-z", "--raw", "--no-renames", "--no-abbrev", &self.trees[0], &self.trees[1], "--"])?;
        let fields: Vec<&str> = listed.split_terminator('\0').collect();
        let mut files: Vec<ChangedFile> = fields.as_chunks::<2>().0.iter().filter_map(|[header, file_path]| changed_file(header, file_path)).collect();
        let directly_changed: HashSet<String> = files.iter().map(|changed| changed.file_path.clone()).collect();
        self.ensure_tree_entries(1)?;
        let mut head_symlinks: Vec<(String, Entry)> = self.tree_entries[1]
            .as_ref()
            .into_iter()
            .flatten()
            .filter(|(file_path, entry)| entry.kind == EntryKind::Symlink && !directly_changed.contains(*file_path))
            .map(|(file_path, entry)| (file_path.clone(), entry.clone()))
            .collect();
        head_symlinks.sort_by(|left, right| left.0.cmp(&right.0));
        for (symlink_path, head_entry) in head_symlinks {
            let Some((target_path, _)) = self.resolve_path(1, &symlink_path)? else {
                continue;
            };
            if directly_changed.contains(&target_path) && !is_extensionless_alias(&symlink_path, &target_path) {
                self.ensure_tree_entries(0)?;
                let base_entry = self.entry_in(0, &symlink_path);
                files.push(ChangedFile { file_path: symlink_path, entries: [base_entry, Some(head_entry)] });
            }
        }
        Ok(files)
    }

    fn announced_size(&mut self, blob: &str) -> Result<usize, String> {
        let mut header = String::new();
        writeln!(self.requests, "{blob}").and_then(|()| self.answers.read_line(&mut header)).map_err(|failure| cut_short(&failure))?;
        let size = header.trim_end().rsplit(' ').next().and_then(|field| field.parse().ok());
        size.ok_or_else(|| format!("git cat-file answered `{}`", header.trim_end()))
    }

    fn drain_oversized(&mut self, size: usize) -> Result<FileSummary, String> {
        let mut remaining = size;
        let mut prefix_bytes = Vec::with_capacity(size.min(MAX_PREFIX_BYTES));
        let mut counter = LineCounter::default();
        let mut buffer = [0u8; 16_384];
        while remaining > 0 {
            let wanted = remaining.min(buffer.len());
            let count = self.answers.read(&mut buffer[..wanted]).map_err(|failure| cut_short(&failure))?;
            if count == 0 {
                return Err(format!("git cat-file sent {} of {size} bytes", size - remaining));
            }
            let chunk = &buffer[..count];
            let keep = MAX_PREFIX_BYTES.saturating_sub(prefix_bytes.len()).min(chunk.len());
            prefix_bytes.extend_from_slice(&chunk[..keep]);
            counter.feed(chunk);
            remaining -= count;
        }
        let mut separator = [0u8; 1];
        self.answers.read_exact(&mut separator).map_err(|failure| cut_short(&failure))?;
        Ok(FileSummary { prefix: String::from_utf8_lossy(&prefix_bytes).into_owned(), lines: counter.total() })
    }

    fn read_exact_blob(&mut self, size: usize) -> Result<String, String> {
        let mut announced = self.answers.by_ref().take(size as u64 + 1);
        let mut content = Vec::with_capacity(size + 1);
        let read_size = announced.read_to_end(&mut content).map_err(|failure| cut_short(&failure))?;
        if read_size <= size {
            return Err(format!("git cat-file sent {read_size} of {size} bytes"));
        }
        content.truncate(size);
        Ok(String::from_utf8_lossy(&content).into_owned())
    }

    fn read_blob(&mut self, oid: &str) -> Result<ReadBlob, String> {
        let size = self.announced_size(oid)?;
        if size > MAX_JUDGED_BYTES {
            return Ok(ReadBlob::Oversized(self.drain_oversized(size)?));
        }
        Ok(ReadBlob::Small(self.read_exact_blob(size)?))
    }

    fn expand_symlink(&mut self, blob: &str, resolved: &mut Vec<String>, pending: &mut Vec<String>) -> Result<bool, String> {
        let size = self.announced_size(blob)?;
        if size > MAX_SYMLINK_BYTES {
            let _ = self.drain_oversized(size)?;
            return Ok(false);
        }
        let target = self.read_exact_blob(size)?;
        if target.is_empty() || target.starts_with('/') || target.contains('\0') {
            return Ok(false);
        }
        resolved.pop();
        pending.extend(target.split('/').filter(|segment| !segment.is_empty()).rev().map(str::to_owned));
        Ok(true)
    }

    fn resolve_path(&mut self, tree_index: usize, start_path: &str) -> Result<Option<(String, Entry)>, String> {
        self.ensure_tree_entries(tree_index)?;
        let mut pending: Vec<String> = start_path.split('/').filter(|part| !part.is_empty()).rev().map(str::to_owned).collect();
        let mut resolved: Vec<String> = Vec::new();
        let mut hops = 0usize;
        while let Some(part) = pending.pop() {
            let Some(should_check) = step_component(&mut resolved, part) else {
                return Ok(None);
            };
            if !should_check {
                continue;
            }
            let current = resolved.join("/");
            let found = self.entry_in(tree_index, &current);
            if found.is_none() && pending.is_empty() {
                return Ok(None);
            }
            let Some(entry) = found else {
                continue;
            };
            if entry.kind == EntryKind::Regular {
                return Ok(pending.is_empty().then_some((current, entry)));
            }
            hops += 1;
            if hops > MAX_SYMLINK_HOPS || !self.expand_symlink(&entry.blob, &mut resolved, &mut pending)? {
                return Ok(None);
            }
        }
        Ok(None)
    }

    fn read_entry(&mut self, tree_index: usize, file_path: &str, entry: Option<&Entry>) -> Result<ReadBlob, String> {
        let Some(entry) = entry else {
            return Ok(ReadBlob::Small(String::new()));
        };
        if entry.kind == EntryKind::Symlink {
            let Some((_, target)) = self.resolve_path(tree_index, file_path)? else {
                return Ok(ReadBlob::Small(String::new()));
            };
            return self.read_blob(&target.blob);
        }
        self.read_blob(&entry.blob)
    }

    pub fn change_of(&mut self, changed: &ChangedFile) -> Result<ChangedContent, String> {
        let before = self.read_entry(0, &changed.file_path, changed.entries[0].as_ref())?;
        let after = self.read_entry(1, &changed.file_path, changed.entries[1].as_ref())?;
        match (before, after) {
            (ReadBlob::Small(old_text), ReadBlob::Small(new_text)) => Ok(ChangedContent::Small(FileChange::whole(changed.file_path.clone(), old_text, new_text))),
            (ReadBlob::Small(old_text), ReadBlob::Oversized(after_summary)) => Ok(ChangedContent::Oversized { before: summary_of(&old_text), after: after_summary }),
            (ReadBlob::Oversized(before_summary), ReadBlob::Small(new_text)) => Ok(ChangedContent::Oversized { before: before_summary, after: summary_of(&new_text) }),
            (ReadBlob::Oversized(before_summary), ReadBlob::Oversized(after_summary)) => Ok(ChangedContent::Oversized { before: before_summary, after: after_summary }),
        }
    }

    pub fn close(self) -> Result<(), String> {
        let Self { mut git, requests, answers, .. } = self;
        drop((requests, answers));
        let status = git.wait().map_err(|failure| format!("git cat-file was lost: {failure}"))?;
        if status.success() { Ok(()) } else { Err("git cat-file failed".to_owned()) }
    }
}
