use super::{EditReader, Replacement, change_read_by, edited, edited_in_place, path_under, text_field, written};
use crate::judge::FileChange;
use crate::repository_lint::after_edit::EditedFile;
use serde_json::Value;

pub const EDIT_READERS: [(&str, EditReader); 3] = [("Write", whole_file), ("Edit", one_edit), ("MultiEdit", several_edits)];

fn replacement_of(edit: &Value) -> Option<Replacement> {
    let is_every_occurrence = edit.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
    Some(Replacement::new(text_field(edit, "old_string")?, text_field(edit, "new_string")?, is_every_occurrence))
}

fn file_path_of(tool_input: &Value) -> Option<String> {
    text_field(tool_input, "file_path").map(str::to_owned)
}

fn whole_file(tool_input: &Value) -> Option<FileChange> {
    written(file_path_of(tool_input)?, text_field(tool_input, "content")?)
}

fn one_edit(tool_input: &Value) -> Option<FileChange> {
    edited(file_path_of(tool_input)?, vec![replacement_of(tool_input)?])
}

fn several_edits(tool_input: &Value) -> Option<FileChange> {
    let edits = tool_input.get("edits")?.as_array()?;
    edited(file_path_of(tool_input)?, edits.iter().map(replacement_of).collect::<Option<_>>()?)
}

pub fn changes_of(payload: &Value) -> Vec<FileChange> {
    let read = || change_read_by(&EDIT_READERS, text_field(payload, "tool_name")?, payload.get("tool_input")?);
    read().into_iter().collect()
}

pub fn edited_files(payload: &Value) -> Vec<EditedFile> {
    let file_path = payload.get("tool_input").and_then(file_path_of);
    file_path.map(|named| edited_in_place(path_under(text_field(payload, "cwd"), &named))).unwrap_or_default()
}
