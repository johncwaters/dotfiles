use super::patch::{FilePatch, Matcher, Operation, file_patches};
use super::{Baseline, Replacement, edited, path_under, read_baseline, text_field, written};
use crate::judge::FileChange;
use crate::repository_lint::after_edit::EditedFile;
use serde_json::Value;

pub const EDIT_TOOL: &str = "apply_patch";

fn added(file_path: String, file_patch: &FilePatch) -> Option<FileChange> {
    let new_lines: Vec<&str> = file_patch.hunks.iter().flat_map(|hunk| hunk.new_lines.iter().map(String::as_str)).collect();
    written(file_path, &new_lines.iter().map(|line| format!("{line}\n")).collect::<String>())
}

fn updated(file_path: String, read_path: &str, file_patch: &FilePatch, matcher: &mut Matcher) -> Option<FileChange> {
    match read_baseline(read_path) {
        Baseline::Text(before) => {
            let after = file_patch.applied_to(&before, matcher)?;
            Some(FileChange::whole(file_path, before, after))
        }
        Baseline::Missing => {
            let hunks = file_patch.hunks.iter();
            edited(file_path, hunks.map(|hunk| Replacement::new(&hunk.old_lines.join("\n"), &hunk.new_lines.join("\n"), false)).collect())
        }
        Baseline::TooLarge | Baseline::Unreadable => None,
    }
}

fn change_of(file_patch: &FilePatch, working_directory: Option<&str>, matcher: &mut Matcher) -> Option<FileChange> {
    let file_path = path_under(working_directory, &file_patch.written_path);
    match file_patch.operation {
        Operation::Add => added(file_path, file_patch),
        Operation::Update => updated(file_path, &path_under(working_directory, &file_patch.read_path), file_patch, matcher),
        Operation::Delete => None,
    }
}

fn patches_in(payload: &Value) -> Vec<FilePatch> {
    if text_field(payload, "tool_name") != Some(EDIT_TOOL) {
        return Vec::new();
    }
    let patch_text = payload.get("tool_input").and_then(|tool_input| text_field(tool_input, "command"));
    patch_text.and_then(file_patches).unwrap_or_default()
}

pub fn changes_of(payload: &Value) -> Vec<FileChange> {
    let mut matcher = Matcher::new();
    patches_in(payload).iter().filter_map(|file_patch| change_of(file_patch, text_field(payload, "cwd"), &mut matcher)).collect()
}

pub fn edited_files(payload: &Value) -> Vec<EditedFile> {
    let under = |file_path: &str| path_under(text_field(payload, "cwd"), file_path);
    let patches = patches_in(payload).into_iter().filter(|file_patch| file_patch.operation != Operation::Delete);
    patches.map(|file_patch| EditedFile { read_path: under(&file_patch.read_path), written_path: under(&file_patch.written_path) }).collect()
}
