use super::text_branches::branch_offsets;
use crate::source::masked::MaskedText;
use crate::text::first_word_of;

const TAB_WIDTH: usize = 8;

struct IndentedLanguage {
    openers: &'static [&'static str],
    openers_with_their_own_else: &'static [&'static str],
    closer: &'static str,
    is_else: fn(&str) -> bool,
    branches: fn(&str) -> Vec<usize>,
}

const COLON_BLOCKS: IndentedLanguage = IndentedLanguage {
    openers: &["if", "elif", "for", "while", "try", "except"],
    openers_with_their_own_else: &["for", "while", "try", "except"],
    closer: "else",
    is_else: is_colon_else,
    branches: colon_branches,
};
const RUBY_BLOCKS: IndentedLanguage = IndentedLanguage {
    openers: &["begin", "rescue", "if", "unless", "case", "while", "until", "for", "def", "class", "module"],
    openers_with_their_own_else: &["rescue"],
    closer: "end",
    is_else: |line| first_word_of(line) == "else",
    branches: branch_offsets,
};

fn is_colon_else(line: &str) -> bool {
    line.strip_prefix("else").is_some_and(|rest| rest.trim_start().starts_with(':'))
}

fn colon_branches(line: &str) -> Vec<usize> {
    let code = line.trim_start();
    if is_colon_else(code) || first_word_of(code) == "elif" { vec![line.len() - code.len()] } else { Vec::new() }
}

fn indentation_of(line: &str) -> usize {
    line.chars().take_while(|letter| letter.is_whitespace()).map(|letter| if letter == '\t' { TAB_WIDTH } else { 1 }).sum()
}

fn branches_in(masked: &MaskedText, language: &IndentedLanguage) -> Vec<usize> {
    let mut open_blocks: Vec<(usize, String)> = Vec::new();
    let mut offsets = Vec::new();
    for line in masked.lines_with_code() {
        let code = line.code.trim();
        let indentation = indentation_of(&line.code);
        open_blocks.retain(|(depth, _)| *depth <= indentation);
        let opener = open_blocks.iter().find(|(depth, _)| *depth == indentation).map(|(_, word)| word.as_str());
        let is_exempt = (language.is_else)(code) && opener.is_some_and(|word| language.openers_with_their_own_else.contains(&word));
        if !is_exempt {
            offsets.extend((language.branches)(&line.code).into_iter().map(|offset| line.start + offset));
        }
        let word = first_word_of(code.strip_prefix("async ").unwrap_or(code)).to_owned();
        let is_opener = language.openers.contains(&word.as_str());
        if is_opener || word == language.closer {
            open_blocks.retain(|(depth, _)| *depth != indentation);
        }
        if is_opener {
            open_blocks.push((indentation, word));
        }
    }
    offsets
}

pub fn outside_a_loop(masked: &MaskedText) -> Vec<usize> {
    branches_in(masked, &COLON_BLOCKS)
}

pub fn outside_a_rescue(masked: &MaskedText) -> Vec<usize> {
    branches_in(masked, &RUBY_BLOCKS)
}
