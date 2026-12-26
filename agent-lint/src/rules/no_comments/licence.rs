use super::directives::says_a_sentence;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::comments::{Commented, Run};
use crate::text::is_word_byte;

const MAX_NOTICE_WORDS: usize = 16;
const MAX_HEADER_COMMENTS: usize = 200;
const MIN_SENTENCE_END_LETTERS: usize = 4;
const MAX_NOTICE_BYTES: usize = 400;
const LICENCE_EXPRESSION: &str = r"(?i)\bSPDX-License-Identifier:\s*\(*[\w.+-]+\)*(?:\s+(?:AND|OR|WITH)\s+\(*[\w.+-]+\)*)*\s*$";

static LICENCE_ID: Pattern = Pattern::new(LICENCE_EXPRESSION);
static COPYRIGHT_NOTICE: Pattern = Pattern::new(r"(?i)^\W*(?:rem\s+)?(?:SPDX-FileCopyrightText:|(?:portions )?(?:copyright\b|\(c\)|©)(?=.*(?:\d{4}|\(c\)|©|all rights reserved)))");
static HOLDER: Pattern = Pattern::new(concat!(
    r"(?i)\bthe (?:[\w.'&-]+ ){0,6}(?:authors?|contributors?|project|foundation|team|developers?|owners?|community|regents|university|group|company|corporation|committers|maintainers|holders?)\b",
    r"|\b(?:and|or) its (?:affiliates|subsidiaries|contributors|licensors|affiliated)\b",
));
static GRANT: Pattern = Pattern::new(concat!(
    r"(?i)\b(?:(?:dual[- ])?licen[sc]ed (?:under|to (?:the|you|[\w.]+ under))\b|(?:use|file|code|form|software|program|project|package|library) is (?:governed by|subject to the terms)",
    r"|permission (?:is (?:hereby )?granted|to use, copy)|redistributions? (?:and use|of source|in (?:source|binary))|(?:is|are) free software",
    r"|(?:released|distributed|available|provided) (?:in|into|under|as)\b.*(?:licen[sc]e|public domain|as is)|unlicen[sc]e|(?:in|into|to) the public domain|public domain dedication",
    r"|terms of use\b|see (?:the )?(?:copyright|licen[sc]e)\b)",
));
static LEGAL_TERMS: Pattern = Pattern::new(concat!(
    r"(?i)copyright|\(c\)|©|all rights? reserved|\bSPDX-|\bGNU\b|\btrademark|\bpatents?\b|warrant(?:y|ies)\b|merchantab|\bliabilit(?:y|ies)\b|\bliable (?:for|to you)\b",
    r"|licen[sc](?:e[ds]?|ing|ors?|ees?)?\b(?!\s+(?:servers?|services?|keys?|checks?|pages?|api|managers?|scanners?|plates?)\b)",
    r"|redistributions? (?:and use|of source|in (?:source|binary)|of this)|redistributed? (?:it|this|freely|under|and/or|in|copies)|free software|public domain",
    r"|permission (?:is (?:hereby )?granted|to use, copy|notice)|permissions and limitations|(?:prior|specific|written|express) (?:permission|authorization|consent)|hereby granted|free of charge|with or without (?:fee|modification)",
    r"|\bas[- ]is\W+(?:basis|without|with no)|(?:provided|distributed|available|offered|supplied)\W+as[- ]is\b|in no event (?:shall|will|are|is|does|can|unless)|disclaims? (?:all|any)|disclaimed|(?:following|above) disclaimer",
    r"|(?:for|any|consequential|incidental|special|punitive|exemplary|other) damages|damages (?:arising|resulting|however)|endorse or promote|(?:above|this) notice (?:may|must|shall|appears|and)|following conditions",
    r"|terms and conditions|terms of (?:use|service|the (?:gnu|mozilla|apache|mit|bsd|eclipse))|(?:under|to|by|with|accept) (?:the |these )?(?:same )?terms\b",
    r"|may not be (?:\w+, ){0,3}(?:or )?(?:copied|modified|distributed)|carrying such notice|AUTHORS file|\bauthors?:|^\W*(?:originally |first )?written (?:by|in)\b|^\W*original (?:source|work|code|project):\s+\S+\s*$",
    r"|you may not use this file|copy of the (?:MPL|GPL|LGPL|AGPL)|misrepresented|altered source|origin of this software|acknowledge?ment in the product|(?:required|permitted|allowed|prohibited) by (?:applicable )?law",
));
static FINISHED_GRANT: Pattern =
    Pattern::new(concat!(r"(?i)\blicen[sc]ed under (?:the |an? )?(?:[\w.+-]+ ){0,3}?", r"(?:licen[sc]es?|MIT|ISC|CC0[\w.-]*|(?:BSD|Apache|[AL]?GPL|MPL|EPL|EUPL)[\w.+-]*|v?\d[\d.]*)$",));
static CONTINUATION: Pattern = Pattern::new(r"(?i)^(?:\W|(?:found|that|which|available|as|and|or|with|in|into|at|see|version|by|for|from|on|of|if|unless|included|contained|located|accompanying)\b)");
static MEMBERSHIP: Pattern = Pattern::new(r"(?i)^\W*this (?:(?:source )?file|(?:source )?code|module|software|program|package|library) is (?:a )?part of (?:the )?[\w@/.-]+(?:\s+[\w@/.-]+){0,3}\W*$");
static BEFORE_FIRST_COMMENT: Pattern = Pattern::new(r"^(?:#![^\n]*\n)?(?:<\?php)?\s*$");

struct Sentence {
    first_line: usize,
    last_line: usize,
    text: String,
}

fn is_notice(sentence: &str) -> bool {
    let is_short = sentence.split_whitespace().count() <= MAX_NOTICE_WORDS && !says_a_sentence(&HOLDER.removed_from(sentence));
    LICENCE_ID.matches(sentence) || (is_short && COPYRIGHT_NOTICE.matches(sentence))
}

fn is_legal(sentence: &str) -> bool {
    if COPYRIGHT_NOTICE.matches(sentence) || sentence.contains("SPDX-License-Identifier") {
        return is_notice(sentence);
    }
    LEGAL_TERMS.matches(sentence) || MEMBERSHIP.matches(sentence)
}

fn ends_a_sentence(word: &str) -> bool {
    word.ends_with('.') && word.trim_end_matches('.').bytes().filter(u8::is_ascii_alphabetic).count() >= MIN_SENTENCE_END_LETTERS
}

pub fn without_markers(line: &str) -> &str {
    let opened = line.trim_start_matches(|letter: char| "/*#;%-<!{\"'@".contains(letter) || letter.is_whitespace());
    let (first_word, later_words) = opened.split_once(' ').unwrap_or((opened, ""));
    let worded = if first_word.eq_ignore_ascii_case("rem") { later_words } else { opened };
    worded.trim_end_matches(|letter: char| "*/->}#".contains(letter) || letter.is_whitespace())
}

fn ends_a_grant(words: &str, next_line: Option<&&str>) -> bool {
    FINISHED_GRANT.matches(words) && !next_line.is_some_and(|next| CONTINUATION.matches(without_markers(next)))
}

fn is_whole_notice(sentence: &str) -> bool {
    sentence.len() <= MAX_NOTICE_BYTES && COPYRIGHT_NOTICE.matches(sentence)
}

fn sentences_of(lines: &[&str]) -> Vec<Sentence> {
    let mut sentences: Vec<Sentence> = Vec::new();
    let mut is_open = false;
    for (index, line) in lines.iter().enumerate() {
        let words = without_markers(line);
        is_open = is_open && words.bytes().any(is_word_byte) && !COPYRIGHT_NOTICE.matches(words) && !words.contains("SPDX-");
        for word in words.split_whitespace() {
            if !is_open {
                sentences.push(Sentence { first_line: index, last_line: index, text: String::new() });
            }
            if let Some(sentence) = sentences.last_mut() {
                sentence.last_line = index;
                sentence.text.push_str(word);
                sentence.text.push(' ');
            }
            is_open = !ends_a_sentence(word);
        }
        is_open = is_open && !words.contains("SPDX-") && !ends_a_grant(words, lines.get(index + 1)) && sentences.last().is_some_and(|sentence| !is_whole_notice(&sentence.text));
    }
    sentences
}

fn has_only_comments_before(commented: &Commented, run: &Run) -> bool {
    let mut header_end = 0;
    for comment in commented.comments.iter().take(MAX_HEADER_COMMENTS).take_while(|comment| comment.range.start <= run.range.start) {
        if !BEFORE_FIRST_COMMENT.matches(&commented.text[header_end..comment.range.start.max(header_end)]) {
            return false;
        }
        header_end = comment.range.end;
    }
    header_end >= run.range.start
}

fn may_open_with_a_licence(commented: &Commented, run: &Run) -> bool {
    matches!(commented.language, Language::Markup | Language::Astro | Language::Markdown | Language::Mdx) || has_only_comments_before(commented, run)
}

pub fn legal_lines(commented: &Commented, run: &Run) -> Vec<bool> {
    let lines: Vec<&str> = run.lines.iter().map(|line| line.text).collect();
    let nothing = vec![false; lines.len()];
    let names_a_licence = lines.iter().any(|line| COPYRIGHT_NOTICE.matches(line) || LICENCE_ID.matches(without_markers(line)) || GRANT.matches(line));
    if !names_a_licence || !may_open_with_a_licence(commented, run) {
        return nothing;
    }
    let sentences = sentences_of(&lines);
    let mut is_legal_line = vec![true; lines.len()];
    for sentence in sentences.iter().filter(|sentence| !is_legal(sentence.text.trim())) {
        is_legal_line[sentence.first_line..=sentence.last_line].fill(false);
    }
    is_legal_line
}
