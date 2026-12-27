use nix::fcntl::OFlag;
use std::borrow::Cow;
use std::fs::OpenOptions;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::ops::Range;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub fn is_word_at(code: &str, start: usize, word: &str) -> bool {
    let bytes = code.as_bytes();
    let end = start + word.len();
    code[start..].starts_with(word) && !bytes.get(end).is_some_and(|byte| is_word_byte(*byte)) && !start.checked_sub(1).is_some_and(|before| is_word_byte(bytes[before]))
}

pub fn words_in<'code>(code: &'code str, word: &'code str) -> impl DoubleEndedIterator<Item = usize> + 'code {
    let starts: Vec<usize> = code.match_indices(word).map(|(start, _)| start).filter(|start| is_word_at(code, *start, word)).collect();
    starts.into_iter()
}

pub fn first_word_of(text: &str) -> &str {
    let end = text.bytes().position(|byte| !is_word_byte(byte)).unwrap_or(text.len());
    &text[..end]
}

pub struct Lines<'text> {
    text: &'text str,
    starts: Vec<usize>,
}

impl<'text> Lines<'text> {
    pub fn of(text: &'text str) -> Self {
        let after_newlines = text.match_indices('\n').map(|(newline, _)| newline + 1);
        Self { text, starts: std::iter::once(0).chain(after_newlines).collect() }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    pub fn number_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset).saturating_sub(1)
    }

    pub fn trimmed(&self, number: usize) -> &'text str {
        let end = self.starts.get(number + 1).copied().unwrap_or(self.text.len());
        self.text[self.starts[number]..end].trim()
    }

    pub fn start_of(&self, line_number: usize) -> Option<usize> {
        line_number.checked_sub(1).and_then(|index| self.starts.get(index).copied())
    }

    pub fn text(&self) -> &'text str {
        self.text
    }
}

pub fn plain_text(text: &str) -> Cow<'_, str> {
    let without_mark = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !without_mark.contains('\r') {
        return Cow::Borrowed(without_mark);
    }
    Cow::Owned(without_mark.replace("\r\n", "\n").replace('\r', "\n"))
}

pub fn floor_boundary(text: &str, offset: usize) -> usize {
    (0..=offset.min(text.len())).rev().find(|candidate| text.is_char_boundary(*candidate)).unwrap_or_default()
}

pub fn ceil_boundary(text: &str, offset: usize) -> usize {
    (offset..text.len()).find(|candidate| text.is_char_boundary(*candidate)).unwrap_or(text.len())
}

pub fn shortened(text: &str, max_characters: usize) -> String {
    text.chars().take(max_characters).collect()
}

pub fn blanked(text: &str) -> String {
    filled(text, ' ')
}

pub fn filled(text: &str, fill: char) -> String {
    text.bytes().map(|byte| if byte == b'\n' { '\n' } else { fill }).collect()
}

pub fn fingerprint_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

pub fn read_regular_file(path: &Path, max_bytes: usize) -> Option<String> {
    let file = OpenOptions::new().read(true).custom_flags(OFlag::O_NONBLOCK.bits()).open(path).ok()?;
    if !file.metadata().is_ok_and(|found| found.is_file()) {
        return None;
    }
    let mut bytes = Vec::new();
    let size = file.take(max_bytes as u64 + 1).read_to_end(&mut bytes).ok()?;
    (size <= max_bytes).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

pub fn merge_sorted_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
            continue;
        }
        merged.push(range);
    }
    merged
}

pub fn ranges_contain_offset(ranges: &[Range<usize>], offset: usize) -> bool {
    let index = ranges.partition_point(|range| range.end <= offset);
    ranges.get(index).is_some_and(|range| range.start <= offset)
}

pub fn ranges_contain_range(ranges: &[Range<usize>], target: &Range<usize>) -> bool {
    let index = ranges.partition_point(|range| range.end < target.end);
    ranges.get(index).is_some_and(|range| range.start <= target.start && target.end <= range.end)
}
