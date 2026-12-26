mod directives;
mod doc_tags;
mod languages;
mod licence;
mod preamble;
mod read_in_place;
mod samples;
mod script_metadata;

use crate::language::Language;
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::source::comments::{CommentLine, Commented, Form, Run, RunLine};
use crate::text::is_word_byte;

pub const NO_COMMENTS: Rule = Rule {
    id: "no-comments",
    stage: Stage::Write,
    counting: Counting::EveryNewLine,
    skipped_files: &[],
    counted: Counted { one: "comment line", many: "comment lines" },
    why: "a comment restates the code or goes stale beside it, and no tool checks that it is still true",
    instead: "delete it and let a name carry the reason, with test intent in the test's name; \
              where a file has no names to choose, the commit message holds the reason; \
              where a repo's own check demands doc comments, stop and report the conflict",
    checks: &[Check::Comments { languages: languages::COMMENTED, lines: comment_lines }],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

const BLOCK_MARKERS: [&str; 5] = ["=begin", "=end", "=for comment", "=begin comment", "=end comment"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Prose,
    Tool,
    Wordless,
}

fn has_words(line: &str) -> bool {
    !BLOCK_MARKERS.contains(&line) && (licence::without_markers(line).bytes().any(is_word_byte) || !line.is_ascii())
}

fn is_c_preamble(commented: &Commented, run: &Run) -> bool {
    commented.language == Language::Go && commented.after(run).trim_start().starts_with("import \"C\"")
}

fn is_read_by_a_tool(line: &RunLine, language: Language) -> bool {
    let is_doc_tag = line.is_in_doc_block && doc_tags::is_doc_tag_line(line.text, language);
    is_doc_tag || doc_tags::is_pragma(line.text, line.is_in_doc_block, language) || directives::is_directive(line.text, language)
}

fn tool_lines(commented: &Commented, run: &Run) -> Vec<bool> {
    if is_c_preamble(commented, run) {
        return run.lines.iter().map(|line| !preamble::is_prose_in_c(line.text)).collect();
    }
    let legal_lines = licence::legal_lines(commented, run);
    let lines_read_in_place = read_in_place::lines_read_in_place(commented, run);
    let metadata_lines = if commented.language == Language::Python { script_metadata::metadata_lines(&run.lines) } else { vec![false; run.lines.len()] };
    let type_lines = doc_tags::type_lines(&run.lines, commented.language);
    let output_start = run.lines.iter().position(|line| line.opens_expected_output).unwrap_or(run.lines.len());
    let judged = run.lines.iter().enumerate().map(|(index, line)| {
        let is_known_by_place = [&legal_lines, &metadata_lines, &lines_read_in_place, &type_lines].iter().any(|known| known[index]) || index >= output_start;
        is_known_by_place || is_read_by_a_tool(line, commented.language)
    });
    judged.collect()
}

fn readings_of(commented: &Commented, run: &Run) -> Vec<Reading> {
    if matches!(run.form, Form::StrayString | Form::DocAttribute) {
        return vec![Reading::Prose; run.lines.len()];
    }
    let is_for_a_tool = tool_lines(commented, run);
    let reading = |(line, is_known): (&RunLine, bool)| match (is_known, has_words(line.text)) {
        (true, true) => Reading::Tool,
        (true, false) if directives::is_directive(line.text, commented.language) => Reading::Tool,
        (true, false) => Reading::Wordless,
        (false, true) => Reading::Prose,
        (false, false) => Reading::Wordless,
    };
    run.lines.iter().zip(is_for_a_tool).map(reading).collect()
}

fn judged_run<'text>(commented: &Commented<'text>, run: &Run<'text>) -> Vec<CommentLine<'text>> {
    let readings = readings_of(commented, run);
    let is_wordless = readings.iter().all(|reading| *reading == Reading::Wordless);
    let is_prose = |reading: Reading| !commented.is_generated && (is_wordless || reading == Reading::Prose);
    let judged = run.lines.iter().zip(readings).filter(|(line, _)| !line.text.is_empty());
    judged.map(|(line, reading)| CommentLine { text: line.text, is_prose: is_prose(reading) }).collect()
}

fn comment_lines<'text>(commented: &Commented<'text>) -> Vec<CommentLine<'text>> {
    commented.runs().iter().flat_map(|run| judged_run(commented, run)).collect()
}
