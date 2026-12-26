use super::patch::{FilePatch, Operation, file_patches};
use super::{Baseline, Replacement, edited, path_under, read_baseline, text_field, written};
use crate::judge::FileChange;
use serde_json::Value;

pub const EDIT_TOOL: &str = "apply_patch";

fn added(file_path: String, file_patch: &FilePatch) -> Option<FileChange> {
    let new_lines: Vec<&str> = file_patch.hunks.iter().flat_map(|hunk| hunk.new_lines.iter().map(String::as_str)).collect();
    written(file_path, &new_lines.iter().map(|line| format!("{line}\n")).collect::<String>())
}

fn updated(file_path: String, read_path: &str, file_patch: &FilePatch) -> Option<FileChange> {
    match read_baseline(read_path) {
        Baseline::Text(before) => {
            let after = file_patch.applied_to(&before)?;
            Some(FileChange::whole(file_path, before, after))
        }
        Baseline::Missing => {
            let hunks = file_patch.hunks.iter();
            edited(file_path, hunks.map(|hunk| Replacement::new(&hunk.old_lines.join("\n"), &hunk.new_lines.join("\n"), false)).collect())
        }
        Baseline::TooLarge | Baseline::Unreadable => None,
    }
}

fn change_of(file_patch: &FilePatch, working_directory: Option<&str>) -> Option<FileChange> {
    let file_path = path_under(working_directory, &file_patch.written_path);
    match file_patch.operation {
        Operation::Add => added(file_path, file_patch),
        Operation::Update => updated(file_path, &path_under(working_directory, &file_patch.read_path), file_patch),
        Operation::Delete => None,
    }
}

pub fn changes_of(payload: &Value) -> Vec<FileChange> {
    if text_field(payload, "tool_name") != Some(EDIT_TOOL) {
        return Vec::new();
    }
    let patch_text = payload.get("tool_input").and_then(|tool_input| text_field(tool_input, "command"));
    let patches = patch_text.and_then(file_patches).unwrap_or_default();
    patches.iter().filter_map(|file_patch| change_of(file_patch, text_field(payload, "cwd"))).collect()
}
