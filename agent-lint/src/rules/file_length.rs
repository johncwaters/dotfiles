use crate::file_kind::{FileKind, FileKinds};
use crate::judge::{NewLine, RuleGrowth};
use crate::language::Language::{Astro, C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Lua, Markup, OtherScript, Perl, Php, Python, Ruby, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::language::{Language, extension_of};
use crate::rule::{Check, Counted, Counting, Report, Rule, Stage, WholeFile};
use crate::text::{fingerprint_of, plain_text};

const MAX_LINES: usize = 500;
const PROSE_AND_STUB_EXTENSIONS: [&str; 3] = ["html", "htm", "pyi"];

pub const FILE_LENGTH: Rule = Rule {
    id: "max-file-lines",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test, FileKind::Migration],
    counted: Counted { one: "line past the limit", many: "lines past the limit" },
    why: "a file that long holds several responsibilities, and a reader has to load all of them to change one",
    instead: "split the file by responsibility into files named for what each one does; \
              a file that is already too long may be edited as long as it does not grow",
    checks: &[Check::FileReports {
        languages: &[TypeScript, Tsx, Java, C, CSharp, Go, Rust, Swift, Kotlin, Scala, Dart, Php, Groovy, Python, GdScript, Shell, Ruby, Lua, Perl, Astro, Markup, OtherScript],
        reports: lines_past_the_limit,
    }],
    rewrites: &[],
    passing: &[],
};

fn is_code(file: &WholeFile) -> bool {
    extension_of(file.path).map_or_else(|| file.text.starts_with("#!"), |extension| !PROSE_AND_STUB_EXTENSIONS.contains(&extension.as_str()))
}

fn lines_past_the_limit(file: &WholeFile) -> Vec<Report> {
    let line_count = file.text.lines().count();
    let excess = line_count.saturating_sub(MAX_LINES);
    if excess == 0 || !is_code(file) {
        return Vec::new();
    }
    vec![Report { count: excess, shown: format!("the file has {line_count} lines, the limit is {MAX_LINES}") }]
}

pub struct FileSummary {
    pub prefix: String,
    pub lines: usize,
}

fn excess_in(file_path: &str, summary: &FileSummary) -> usize {
    if summary.lines <= MAX_LINES {
        return 0;
    }
    let readable = plain_text(&summary.prefix);
    let kinds = FileKinds::of_path(file_path).with_header_of(&readable);
    if kinds.include_any_of(FILE_LENGTH.skipped_files) || !is_code(&WholeFile { path: file_path, text: &readable }) {
        return 0;
    }
    summary.lines - MAX_LINES
}

pub fn growth_of_oversized(file_path: &str, before: &FileSummary, after: &FileSummary) -> Option<RuleGrowth> {
    let whole_prefix = if after.prefix.is_empty() { &before.prefix } else { &after.prefix };
    let language = Language::of_file(file_path, &plain_text(whole_prefix))?;
    FILE_LENGTH.check_for(language)?;
    let excess_before = excess_in(file_path, before);
    let excess_after = excess_in(file_path, after);
    let added = i64::try_from(excess_after).ok()? - i64::try_from(excess_before).ok()?;
    if added == 0 {
        return None;
    }
    let shown = format!("the file has {} lines, the limit is {MAX_LINES}", after.lines);
    let new_lines = if added > 0 { vec![NewLine { fingerprint: fingerprint_of(&shown), shown, count: excess_after }] } else { Vec::new() };
    Some(RuleGrowth { rule: &FILE_LENGTH, language, file_path: file_path.to_owned(), added, new_lines, gone_lines: Vec::new(), is_second_reading: false })
}
