use super::patch::{FilePatch, Matcher, Operation, file_patches};
use super::{Baseline, Replacement, edited, path_under, read_baseline, text_field, written};
use crate::file_kind::{FileKind, FileKinds};
use crate::judge::FileChange;
use crate::language::Language;
use crate::repository_lint::after_edit::EditedFile;
use crate::rules::ui_slop::is_token_stylesheet_path;
use serde_json::Value;

pub const EDIT_TOOL: &str = "apply_patch";

const EXEMPTING_KINDS: [FileKind; 6] = [FileKind::Generated, FileKind::Test, FileKind::ToolSettings, FileKind::Migration, FileKind::Svelte, FileKind::DrivesTheProgram];

fn same_language_family(before_language: Language, after_language: Language) -> bool {
    if before_language == after_language {
        return true;
    }
    let is_script = |language: Language| matches!(language, Language::TypeScript | Language::Tsx);
    let is_style = |language: Language| matches!(language, Language::Css | Language::NestedCss);
    (is_script(before_language) && is_script(after_language)) || (is_style(before_language) && is_style(after_language))
}

fn keeps_moved_baseline(read_path: &str, before: &str, written_path: &str, after: &str) -> bool {
    let Some(before_language) = Language::of_file(read_path, before) else {
        return false;
    };
    let Some(after_language) = Language::of_file(written_path, after) else {
        return true;
    };
    if !same_language_family(before_language, after_language) {
        return false;
    }
    let before_kinds = FileKinds::of_path(read_path).with_header_of(before).judged_by_its_code(before_language, before);
    let after_kinds = FileKinds::of_path(written_path).with_header_of(after).judged_by_its_code(after_language, after);
    if EXEMPTING_KINDS.iter().any(|kind| before_kinds.include(*kind) && !after_kinds.include(*kind)) {
        return false;
    }
    !(is_token_stylesheet_path(read_path, before) && !is_token_stylesheet_path(written_path, after))
}

fn added(file_path: String, file_patch: &FilePatch) -> Option<FileChange> {
    let new_lines: Vec<&str> = file_patch.hunks.iter().flat_map(|hunk| hunk.new_lines.iter().map(String::as_str)).collect();
    written(file_path, &new_lines.iter().map(|line| format!("{line}\n")).collect::<String>())
}

fn updated(file_path: String, read_path: &str, file_patch: &FilePatch, matcher: &mut Matcher) -> Option<FileChange> {
    match read_baseline(read_path) {
        Baseline::Text(before) => {
            let after = file_patch.applied_to(&before, matcher)?;
            let baseline = if file_patch.read_path != file_patch.written_path && !keeps_moved_baseline(read_path, &before, &file_path, &after) { String::new() } else { before };
            Some(FileChange::whole(file_path, baseline, after))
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
