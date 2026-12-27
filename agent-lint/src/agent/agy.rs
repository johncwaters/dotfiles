use super::{EditReader, Replacement, appended, change_read_by, edited, edited_in_place, path_under, text_field, written};
use crate::judge::FileChange;
use crate::repository_lint::after_edit::EditedFile;
use serde_json::Value;

struct PairFields {
    file_path: &'static str,
    list: &'static str,
    old: &'static str,
    new: &'static str,
}

const EDIT_FIELDS: PairFields = PairFields { file_path: "Path", list: "Edits", old: "Target", new: "Replacement" };
const REPLACE_FIELDS: PairFields = PairFields { file_path: "TargetFile", list: "ReplacementChunks", old: "TargetContent", new: "ReplacementContent" };

pub const EDIT_READERS: [(&str, EditReader); 5] = [
    ("write_file", whole_file),
    ("create_file", whole_file),
    ("edit_file", |payload| EDIT_FIELDS.change_of(payload)),
    ("replace_file_content", |payload| REPLACE_FIELDS.change_of(payload)),
    ("multi_replace_file_content", |payload| REPLACE_FIELDS.change_of(payload)),
];

fn arguments_of(payload: &Value) -> Option<&Value> {
    payload.pointer("/toolCall/args")
}

fn file_path_of(payload: &Value, field: &str) -> Option<String> {
    Some(path_under(text_field(payload, "cwd"), text_field(arguments_of(payload)?, field)?))
}

impl PairFields {
    fn replacement_of(&self, pair: &Value) -> Option<Replacement> {
        let is_every_occurrence = self.list == EDIT_FIELDS.list || pair.get("AllowMultiple").and_then(Value::as_bool).unwrap_or(false);
        Some(Replacement::new(text_field(pair, self.old)?, text_field(pair, self.new)?, is_every_occurrence))
    }

    fn change_of(&self, payload: &Value) -> Option<FileChange> {
        let arguments = arguments_of(payload)?;
        let listed = arguments.get(self.list).and_then(Value::as_array).map(Vec::as_slice);
        let pairs = listed.unwrap_or(std::slice::from_ref(arguments));
        let replacements = pairs.iter().filter(|pair| pair.is_object()).map(|pair| self.replacement_of(pair)).collect::<Option<_>>()?;
        edited(file_path_of(payload, self.file_path)?, replacements)
    }
}

fn whole_file(payload: &Value) -> Option<FileChange> {
    let arguments = arguments_of(payload)?;
    let file_path = file_path_of(payload, "Path")?;
    let content = text_field(arguments, "Content")?;
    if arguments.get("Append").and_then(Value::as_bool) == Some(true) {
        return appended(file_path, content);
    }
    written(file_path, content)
}

pub fn changes_of(payload: &Value) -> Vec<FileChange> {
    let read = || change_read_by(&EDIT_READERS, text_field(payload.get("toolCall")?, "name")?, payload);
    read().into_iter().collect()
}

pub fn edited_files(payload: &Value) -> Vec<EditedFile> {
    let named = [EDIT_FIELDS.file_path, REPLACE_FIELDS.file_path].into_iter().find_map(|field| file_path_of(payload, field));
    named.map(edited_in_place).unwrap_or_default()
}
