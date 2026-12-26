use crate::file_kind::FileKind;
use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Java, Kotlin, Php, Python, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;

static BRACED: Pattern = Pattern::new(r"\bfor\s*\([^;()]*;\s*;|\bwhile\s*\(\s*(?:true|1|!\s*(?:false|0))\s*\)");
static BARE_WORD: Pattern = Pattern::new(r"\bwhile(?:\s+|(?=[(!]))(?:\(\s*)*(?:true|!\s*(?:\(\s*)*false(?:\s*\))*)(?:\s*\))*\s*[{:]");
static GO: Pattern = Pattern::new(r"\bfor\s+(?:true\s*|;\s*;\s*)?\{(?!\s*select\b)");
static PYTHON: Pattern = Pattern::new(r"\bwhile[ \t]+\(?(?:True|1|not[ \t]+(?:False|0))\)?[ \t]*:|\bin[ \t]+itertools\.count\(");
static LOOP_WORD: Pattern = Pattern::new(r"(?<![\w$.])(?:while|for)\b");
static SHELL: Pattern = Pattern::new(r"(?<![\w-])(?:while[ \t]+(?:true|:)|until[ \t]+false)");
static SHELL_ARITHMETIC: Pattern = Pattern::new(concat!(
    r"(?<![\w-])(?:",
    r"while[ \t]*\(\(\s*(?:(?:!\s*!\s*)*[1-9]\d*|(?:!\s*!\s*)*!\s*0)\s*\)\)",
    r"|until[ \t]*\(\(\s*(?:(?:!\s*!\s*)*0|(?:!\s*!\s*)*!\s*[1-9]\d*)\s*\)\)",
    r"|for[ \t]*\(\([^;)]*;\s*(?:(?:(?:!\s*!\s*)*[1-9]\d*|(?:!\s*!\s*)*!\s*0)\s*)?;",
    r")",
));

pub const ENDLESS_LOOPS: Rule = Rule {
    id: "no-endless-loops",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "loop with no end condition", many: "loops with no end condition" },
    why: "the header says it never ends, so a reader has to find the way out in the body, and a missed one hangs the program",
    instead: "iterate the collection, stream or async iterator that feeds the loop, put the real end condition in the header, or cap the attempts",
    checks: &[
        Check::Text { languages: &[TypeScript, Tsx, Dart, Java, C, CSharp, Kotlin, Php, Scala, Rust, Swift, GdScript, Go, Shell, Python], offsets: endless_loops_in },
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(no-constant-condition)"]).on_lines(|line| is_a_loop(line) && !BRACED.matches(line))),
        Check::Linter(Linted::by(Linter::Oxlint, &["eslint(for-direction)"])),
        Check::Linter(Linted::second_reading_by(Linter::Clippy, &["clippy::infinite_loop"]).at_the_commit()),
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "while (true) {\n  const line = await reader.next();\n  if (line === null) break;\n  show(line);\n}",
            write: "for await (const line of reader) {\n  show(line);\n}",
        },
        Rewrite { languages: &[TypeScript, Tsx], refused: "for (let i = 0; i < rows.length; i--) show(rows[i]);", write: "for (let i = 0; i < rows.length; i++) show(rows[i]);" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "while (\"open\") show(queue.next());", write: "while (queue.isOpen) show(queue.next());" },
        Rewrite {
            languages: &[Dart, Java, C, CSharp, Kotlin, Php, Scala],
            refused: "while (true) { if (queue.isEmpty()) { break; } show(queue.next()); }",
            write: "while (!queue.isEmpty()) { show(queue.next()); }",
        },
        Rewrite {
            languages: &[Rust],
            refused: "fn show_all(queue: &mut Queue) {\n    while true {\n        show(queue.next());\n    }\n}",
            write: "fn show_all(queue: &mut Queue) {\n    while let Some(line) = queue.next() {\n        show(line);\n    }\n}",
        },
        Rewrite { languages: &[Swift], refused: "while true { show(queue.next()) }", write: "while let line = queue.next() { show(line) }" },
        Rewrite { languages: &[GdScript], refused: "while true:\n\tshow(queue.pop_front())", write: "while not queue.is_empty():\n\tshow(queue.pop_front())" },
        Rewrite {
            languages: &[Go],
            refused: "package deck\n\nfunc showAll(lines chan string) {\n\tfor {\n\t\tshow(<-lines)\n\t}\n}",
            write: "package deck\n\nfunc showAll(lines chan string) {\n\tfor line := range lines {\n\t\tshow(line)\n\t}\n}",
        },
        Rewrite { languages: &[Shell], refused: "while true; do\n  read -r line || break\n  show \"$line\"\ndone", write: "while read -r line; do\n  show \"$line\"\ndone" },
        Rewrite { languages: &[Shell], refused: "for ((;;)); do\n  read -r line || break\n  show \"$line\"\ndone", write: "while read -r line; do\n  show \"$line\"\ndone" },
        Rewrite {
            languages: &[Rust],
            refused: "fn wait_done(is_done: bool) {\n    while !false {\n        if is_done { break; }\n    }\n}",
            write: "fn wait_done(is_done: bool) {\n    while !is_done {}\n}",
        },
        Rewrite { languages: &[Python], refused: "while True:\n    show(queue.popleft())", write: "while queue:\n    show(queue.popleft())" },
    ],
    passing: &[Passing {
        languages: &[Go],
        code: "package deck\n\nfunc listen(lines, done chan string) {\n\tfor {\n\t\tselect {\n\t\tcase line := <-lines:\n\t\t\tshow(line)\n\t\tcase <-done:\n\t\t\treturn\n\t\t}\n\t}\n}",
    }],
};

pub fn is_a_loop(line: &str) -> bool {
    LOOP_WORD.matches(line)
}

fn pattern_of(language: Language) -> &'static Pattern {
    match language {
        Python => &PYTHON,
        Go => &GO,
        Shell => &SHELL,
        Rust | Swift | GdScript => &BARE_WORD,
        _ => &BRACED,
    }
}

fn endless_loops_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets: Vec<usize> = pattern_of(masked.language).ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    if masked.language == Shell {
        let arithmetic = SHELL_ARITHMETIC
            .ranges_in(masked.text)
            .into_iter()
            .filter(|found| masked.code[found.start..].starts_with("while") || masked.code[found.start..].starts_with("until") || masked.code[found.start..].starts_with("for"))
            .map(|found| found.start);
        offsets.extend(arithmetic);
        offsets.sort_unstable();
    }
    offsets
}
