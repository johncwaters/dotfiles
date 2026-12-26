use crate::file_kind::FileKind;
use crate::language::Language::{Astro, C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Lua, Markup, OtherScript, Perl, Php, Python, Ruby, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::language::extension_of;
use crate::rule::{Check, Counted, Counting, Report, Rule, Stage, WholeFile};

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
