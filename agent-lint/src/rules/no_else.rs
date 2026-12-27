mod indented_branches;
mod rust_values;
mod text_branches;

use crate::file_kind::FileKind;
use crate::language::Language::{C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Lua, Perl, Php, Python, Ruby, Rust, Scala, Shell, Swift, Tsx, TypeScript};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::Place;

pub const NO_ELSE: Rule = Rule {
    id: "no-else",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "else branch", many: "else branches" },
    why: "an else hides the happy path inside a branch",
    instead: "invert the condition and leave early, then write the work unindented; \
              a chain becomes guard clauses, a lookup map, or a switch whose arms return",
    checks: &[
        Check::Nodes { languages: &[TypeScript, Tsx, Go], node_kinds: &["else"], counts: every_branch },
        Check::Nodes { languages: &[Python], node_kinds: &["else", "elif"], counts: belongs_to_an_if },
        Check::Nodes { languages: &[Rust], node_kinds: &["else", "identifier"], counts: rust_values::runs_statements },
        Check::Text { languages: &[Java, C, CSharp, Php, Groovy, Perl, Lua], offsets: text_branches::every_branch },
        Check::Text { languages: &[Shell], offsets: text_branches::shell_branches },
        Check::Text { languages: &[Swift], offsets: text_branches::outside_a_guard },
        Check::Text { languages: &[Kotlin, Scala], offsets: text_branches::outside_a_value },
        Check::Text { languages: &[Dart], offsets: text_branches::outside_a_collection },
        Check::Text { languages: &[GdScript], offsets: indented_branches::outside_a_loop },
        Check::Text { languages: &[Ruby], offsets: indented_branches::outside_a_rescue },
    ],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx, Java, C, CSharp, Php, Groovy, Dart], refused: "if (ready) { start(); } else { stop(); }", write: "if (!ready) return stop();\nstart();" },
        Rewrite { languages: &[Kotlin, Scala], refused: "if (ready) { start() } else { stop() }", write: "if (!ready) return stop()\nstart()" },
        Rewrite { languages: &[Swift], refused: "if ready { start() } else { stop() }", write: "guard ready else { return stop() }\nstart()" },
        Rewrite {
            languages: &[Go],
            refused: "func run(ready bool) {\n\tif ready {\n\t\tstart()\n\t} else {\n\t\tstop()\n\t}\n}",
            write: "func run(ready bool) {\n\tif !ready {\n\t\tstop()\n\t\treturn\n\t}\n\tstart()\n}",
        },
        Rewrite {
            languages: &[Python],
            refused: "def run(is_ready: bool) -> None:\n    if is_ready:\n        start()\n    else:\n        stop()",
            write: "def run(is_ready: bool) -> None:\n    if not is_ready:\n        return stop()\n    start()",
        },
        Rewrite {
            languages: &[GdScript],
            refused: "func run(ready):\n    if ready:\n        start()\n    else:\n        stop()",
            write: "func run(ready):\n    if not ready:\n        return stop()\n    start()",
        },
        Rewrite {
            languages: &[Rust],
            refused: "fn run(is_ready: bool) {\n    if is_ready {\n        start();\n    } else {\n        stop();\n    }\n}",
            write: "fn run(is_ready: bool) {\n    if !is_ready {\n        return stop();\n    }\n    start();\n}",
        },
        Rewrite {
            languages: &[Rust],
            refused: "fn size(is_ready: bool, is_big: bool) -> u8 {\n    if is_ready {\n        if is_big { 1 } else { 2 }\n    } else {\n        3\n    }\n}",
            write: "fn size(is_ready: bool, is_big: bool) -> u8 {\n    if !is_ready {\n        return 3;\n    }\n    if is_big { 1 } else { 2 }\n}",
        },
        Rewrite { languages: &[Shell], refused: "if ready; then start; else stop; fi", write: "if ! ready; then stop; return; fi\nstart" },
        Rewrite { languages: &[Ruby], refused: "def run\n  if ready\n    start\n  else\n    stop\n  end\nend", write: "def run\n  return stop unless ready\n  start\nend" },
        Rewrite { languages: &[Perl], refused: "if ($ready) { start(); } else { stop(); }", write: "return stop() unless $ready;\nstart();" },
        Rewrite { languages: &[Lua], refused: "if ready then start() else stop() end", write: "if not ready then return stop() end\nstart()" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "const action = ready ? start : stop;" },
        Passing { languages: &[TypeScript, Tsx], code: "const label = 'or else';\nconst banner = `else ${label}`;" },
        Passing { languages: &[Tsx], code: "const note = <p>Do it or else</p>;" },
        Passing { languages: &[Python], code: "for item in items:\n    consume(item)\nelse:\n    finish()" },
        Passing { languages: &[Python], code: "try:\n    start()\nexcept Failure:\n    stop()\nelse:\n    finish()" },
        Passing { languages: &[Python], code: "label = 'yes' if ok else 'no'" },
        Passing { languages: &[Rust], code: "fn size(ready: bool) -> u8 {\n    if ready { 1 } else { 2 }\n}" },
        Passing { languages: &[Rust], code: "fn run() {\n    let Some(deck) = load() else { return; };\n    start(deck);\n}" },
        Passing { languages: &[Rust], code: "fn run() {\n    let size = if ready { measure() } else { return; };\n    start(size);\n}" },
        Passing { languages: &[Swift], code: "guard let deck = load() else { return }" },
        Passing { languages: &[Kotlin], code: "val size = if (ready) 1 else 2\nwhen (size) { 1 -> start()\n else -> stop() }" },
        Passing { languages: &[Dart], code: "final cards = [if (ready) first else second];" },
        Passing { languages: &[C], code: "#ifdef READY\n#else\n#endif" },
        Passing { languages: &[GdScript], code: "for item in items:\n    consume(item)\nelse:\n    finish()" },
        Passing { languages: &[Ruby], code: "begin\n  start\nrescue Failure\n  stop\nelse\n  finish\nend" },
        Passing { languages: &[Shell], code: "cat <<'EOF'\nelse\nEOF\n# else\nmessage=\"or\nelse\"\necho something else\ncase \"$word\" in else) ok ;; esac" },
    ],
};

fn every_branch(_branch: Place) -> bool {
    true
}

fn belongs_to_an_if(branch: Place) -> bool {
    let Some(clause) = branch.parent() else {
        return false;
    };
    clause.kind().ends_with("_clause") && clause.parent().is_some_and(|owner| owner.kind() == "if_statement")
}
