use super::token_ends::{block_end, end_of_line};
use crate::text::is_word_byte;

const POD_COMMENTS: [&str; 2] = ["=for comment", "=begin comment"];
const DATA_SECTIONS: [&str; 2] = ["\n__END__", "\n__DATA__"];

fn is_line_start(text: &str, start: usize) -> bool {
    start == 0 || text.as_bytes()[start - 1] == b'\n'
}

pub fn ruby_block_end(text: &str, start: usize) -> Option<usize> {
    if !text[start..].starts_with("=begin") || !is_line_start(text, start) {
        return None;
    }
    Some(text[start..].find("\n=end").map_or(text.len(), |length| end_of_line(text, start + length + 1)))
}

pub fn pod_comment_end(text: &str, start: usize) -> Option<usize> {
    if !POD_COMMENTS.iter().any(|opening| text[start..].starts_with(opening)) || !is_line_start(text, start) {
        return None;
    }
    Some(text[start..].find("\n=").map_or(text.len(), |length| start + length))
}

pub fn pod_end(text: &str, start: usize) -> Option<usize> {
    let is_command = text[start..].strip_prefix('=').is_some_and(|name| name.starts_with(|letter: char| letter.is_ascii_alphabetic()));
    if !is_command || !is_line_start(text, start) {
        return None;
    }
    let commands = text[start..].match_indices("\n=").map(|(offset, _)| start + offset + 1);
    for command in std::iter::once(start).chain(commands) {
        if text[command..].starts_with("=cut") {
            return Some(end_of_line(text, command));
        }
        if command > start && POD_COMMENTS.iter().any(|opening| text[command..].starts_with(opening)) {
            return Some(command - 1);
        }
    }
    Some(text.len())
}

pub fn data_section_end(text: &str, start: usize) -> Option<usize> {
    let opening = DATA_SECTIONS.iter().find(|opening| text[start..].starts_with(*opening))?;
    let is_alone = text[start + opening.len()..].bytes().next().is_none_or(|after| after == b'\n');
    is_alone.then_some(text.len())
}

pub fn recipe_shebang_end(text: &str, start: usize) -> Option<usize> {
    let is_indented = || text[..start].ends_with([' ', '\t']) && text[..start].trim_end_matches([' ', '\t']).ends_with('\n');
    (text[start..].starts_with("#!/") && is_indented()).then(|| end_of_line(text, start))
}

pub fn blade_comment_end(text: &str, start: usize) -> Option<usize> {
    let is_spaced = text[start..].strip_prefix("{{--").is_some_and(|body| body.starts_with(char::is_whitespace));
    if is_spaced { block_end(text, start, "{{--", "--}}") } else { None }
}

pub fn php_heredoc_end(text: &str, start: usize) -> Option<usize> {
    let opening = text[start..].strip_prefix("<<<")?.trim_start_matches([' ', '\t']);
    let named = opening.trim_start_matches(['"', '\'']);
    let end_word = &named[..named.bytes().position(|byte| !is_word_byte(byte)).unwrap_or(named.len())];
    if end_word.is_empty() {
        return None;
    }
    let mut line_start = end_of_line(text, start) + 1;
    while line_start < text.len() {
        let line_end = end_of_line(text, line_start);
        let line = text[line_start..line_end].trim_start_matches([' ', '\t']);
        if line.strip_prefix(end_word).is_some_and(|after| !after.bytes().next().is_some_and(is_word_byte)) {
            return Some(line_end - line.len() + end_word.len());
        }
        line_start = line_end + 1;
    }
    Some(text.len())
}
