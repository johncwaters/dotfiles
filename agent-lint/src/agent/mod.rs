mod agy;
mod claude;
mod codex;
mod patch;

use crate::judge::{FileChange, MAX_JUDGED_BYTES, Replaced};
use crate::repository_lint::after_edit::EditedFile;
use nix::fcntl::OFlag;
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_REPLAY_WORK_BYTES: usize = 16 * MAX_JUDGED_BYTES;
const MAX_UNMATCHED_PARTS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Agy,
}

pub struct Replacement {
    old: String,
    new: String,
    is_every_occurrence: bool,
}

type EditReader = fn(&Value) -> Option<FileChange>;

pub enum Baseline {
    Text(String),
    Missing,
    TooLarge,
    Unreadable,
}

fn with_plain_line_ends(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

impl Replacement {
    pub fn new(old: &str, new: &str, is_every_occurrence: bool) -> Self {
        Self { old: with_plain_line_ends(old), new: with_plain_line_ends(new), is_every_occurrence }
    }
}

impl Agent {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Agy];

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
        }
    }

    pub fn from_flag(flag: &str) -> Option<Self> {
        let named = flag.strip_prefix("--agent=")?;
        Self::ALL.into_iter().find(|agent| agent.name() == named)
    }

    pub fn edit_tools(self) -> Vec<&'static str> {
        let readers: &[(&str, EditReader)] = match self {
            Self::Claude => &claude::EDIT_READERS,
            Self::Codex => return vec![codex::EDIT_TOOL],
            Self::Agy => &agy::EDIT_READERS,
        };
        readers.iter().map(|(tool_name, _)| *tool_name).collect()
    }

    pub fn changes_of(self, payload: &Value) -> Vec<FileChange> {
        match self {
            Self::Claude => claude::changes_of(payload),
            Self::Codex => codex::changes_of(payload),
            Self::Agy => agy::changes_of(payload),
        }
    }

    pub fn edited_files(self, payload: &Value) -> Vec<EditedFile> {
        if text_field(payload, "error").is_some_and(|failure| !failure.is_empty()) {
            return Vec::new();
        }
        match self {
            Self::Claude => claude::edited_files(payload),
            Self::Codex => codex::edited_files(payload),
            Self::Agy => agy::edited_files(payload),
        }
    }

    pub fn words_after_an_edit(self, payload: &Value, text: &str) -> Option<Value> {
        if self == Self::Agy {
            let answered = text_field(payload, "result").filter(|_| !text.is_empty());
            return Some(answered.map_or_else(|| json!({}), |answer| json!({ "overwriteResult": format!("{answer}\n\n{text}") })));
        }
        (!text.is_empty()).then(|| json!({ "hookSpecificOutput": { "hookEventName": "PostToolUse", "additionalContext": text } }))
    }

    pub fn refusal(self, text: &str) -> Value {
        match self {
            Self::Agy => json!({ "decision": "deny", "reason": text }),
            Self::Claude | Self::Codex => json!({
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "deny",
                    "permissionDecisionReason": text,
                }
            }),
        }
    }
}

pub fn text_field<'payload>(holder: &'payload Value, name: &str) -> Option<&'payload str> {
    holder.get(name)?.as_str()
}

pub fn path_under(working_directory: Option<&str>, file_path: &str) -> String {
    let Some(directory) = working_directory else {
        return file_path.to_owned();
    };
    Path::new(directory).join(file_path).to_string_lossy().into_owned()
}

pub fn read_baseline(file_path: &str) -> Baseline {
    let opened = OpenOptions::new().read(true).custom_flags(OFlag::O_NONBLOCK.bits()).open(file_path);
    let file = match opened {
        Ok(file) => file,
        Err(failure) if failure.kind() == ErrorKind::NotFound => return Baseline::Missing,
        Err(_) => return Baseline::Unreadable,
    };
    if !file.metadata().is_ok_and(|found| found.is_file()) {
        return Baseline::Unreadable;
    }
    let mut bytes = Vec::new();
    match file.take(MAX_JUDGED_BYTES as u64 + 1).read_to_end(&mut bytes) {
        Ok(size) if size > MAX_JUDGED_BYTES => Baseline::TooLarge,
        Ok(_) => Baseline::Text(with_plain_line_ends(&String::from_utf8_lossy(&bytes))),
        Err(_) => Baseline::Unreadable,
    }
}

fn edited_in_place(file_path: String) -> Vec<EditedFile> {
    vec![EditedFile { read_path: file_path.clone(), written_path: file_path }]
}

fn change_read_by(readers: &[(&str, EditReader)], tool_name: &str, payload: &Value) -> Option<FileChange> {
    let (_, read) = readers.iter().find(|(known_name, _)| *known_name == tool_name)?;
    read(payload)
}

pub fn written(file_path: String, content: &str) -> Option<FileChange> {
    match read_baseline(&file_path) {
        Baseline::Text(before) => Some(FileChange::whole(file_path, before, content.to_owned())),
        Baseline::Missing => Some(FileChange::whole(file_path, String::new(), content.to_owned())),
        Baseline::TooLarge | Baseline::Unreadable => None,
    }
}

pub fn appended(file_path: String, content: &str) -> Option<FileChange> {
    match read_baseline(&file_path) {
        Baseline::Text(before) => {
            let addition = with_plain_line_ends(content);
            let mut after = String::with_capacity(before.len() + addition.len());
            after.push_str(&before);
            after.push_str(&addition);
            Some(FileChange { supplied: Some(addition), ..FileChange::whole(file_path, before, after) })
        }
        Baseline::Missing => Some(FileChange::whole(file_path, String::new(), content.to_owned())),
        Baseline::TooLarge | Baseline::Unreadable => None,
    }
}

enum Replay {
    Text(String),
    TooLarge,
    Unmatched,
}

fn plain_quote(letter: char) -> char {
    match letter {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        _ => letter,
    }
}

fn text_with_other_quotes<'text>(text: &'text str, wanted: &str) -> Option<&'text str> {
    let plain_wanted: String = wanted.chars().map(plain_quote).collect();
    let plain_text: String = text.chars().map(plain_quote).collect();
    let letters_before = plain_text[..plain_text.find(&plain_wanted)?].chars().count();
    let start = text.char_indices().nth(letters_before)?.0;
    let end = text[start..].char_indices().nth(wanted.chars().count()).map_or(text.len(), |(length, _)| start + length);
    Some(&text[start..end])
}

fn has_curly_quotes(text: &str) -> bool {
    text.contains(['\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}'])
}

fn matched_target<'text>(text: &'text str, wanted: &'text str) -> Option<&'text str> {
    if text.contains(wanted) {
        return Some(wanted);
    }
    if !has_curly_quotes(text) && !has_curly_quotes(wanted) {
        return None;
    }
    text_with_other_quotes(text, wanted)
}

fn replayed(baseline: &str, replacements: &[Replacement]) -> Replay {
    let mut text = baseline.to_owned();
    let mut work_bytes = 0usize;
    for replacement in replacements {
        let step_cost = text.len().max(replacement.old.len()).max(replacement.new.len()).max(1024);
        work_bytes = work_bytes.saturating_add(step_cost);
        if work_bytes > MAX_REPLAY_WORK_BYTES {
            return Replay::TooLarge;
        }
        if replacement.old.is_empty() && text.is_empty() {
            if replacement.new.len() > MAX_JUDGED_BYTES {
                return Replay::TooLarge;
            }
            text.clone_from(&replacement.new);
            continue;
        }
        if replacement.old.is_empty() {
            return Replay::Unmatched;
        }
        let Some(old) = matched_target(&text, &replacement.old) else {
            if replacement.is_every_occurrence {
                continue;
            }
            return Replay::Unmatched;
        };
        let limit = if replacement.is_every_occurrence { usize::MAX } else { 1 };
        let count = text.matches(old).take(limit).count();
        let next_len = text.len().saturating_sub(count.saturating_mul(old.len())).saturating_add(count.saturating_mul(replacement.new.len()));
        work_bytes = work_bytes.saturating_add(next_len.saturating_sub(step_cost));
        if next_len > MAX_JUDGED_BYTES || work_bytes > MAX_REPLAY_WORK_BYTES {
            return Replay::TooLarge;
        }
        text = text.replacen(old, &replacement.new, limit);
    }
    Replay::Text(text)
}

pub fn edited(file_path: String, replacements: Vec<Replacement>) -> Option<FileChange> {
    let first_new = replacements.first()?.new.clone();
    let supplied = Some(replacements.iter().map(|replacement| replacement.new.as_str()).collect::<Vec<_>>().join("\n"));
    let (baseline, is_known) = match read_baseline(&file_path) {
        Baseline::Text(before) => (before, true),
        Baseline::Missing => (String::new(), true),
        Baseline::Unreadable => (String::new(), false),
        Baseline::TooLarge => return None,
    };
    match replayed(&baseline, &replacements) {
        Replay::Text(after) if is_known && !(baseline.is_empty() && after.is_empty()) => return Some(FileChange { supplied, ..FileChange::whole(file_path, baseline, after) }),
        Replay::TooLarge => return None,
        Replay::Text(_) | Replay::Unmatched => {}
    }
    let parts_bytes: usize = replacements.iter().map(|replacement| replacement.old.len().saturating_add(replacement.new.len())).sum();
    if replacements.len() > MAX_UNMATCHED_PARTS || parts_bytes > MAX_JUDGED_BYTES {
        return None;
    }
    let whole_content = if baseline.is_empty() { first_new } else { baseline };
    let parts = replacements.into_iter().map(|replacement| Replaced { before: replacement.old, after: replacement.new }).collect();
    Some(FileChange { file_path, whole_content, is_whole: false, parts, supplied })
}
