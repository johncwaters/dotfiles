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

    pub fn number_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset).saturating_sub(1)
    }

    pub fn trimmed(&self, number: usize) -> &'text str {
        let end = self.starts.get(number + 1).copied().unwrap_or(self.text.len());
        self.text[self.starts[number]..end].trim()
    }
}

pub fn floor_boundary(text: &str, offset: usize) -> usize {
    (0..=offset.min(text.len())).rev().find(|candidate| text.is_char_boundary(*candidate)).unwrap_or_default()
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
