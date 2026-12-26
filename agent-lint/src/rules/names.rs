mod binding;
mod dart;
mod number;
mod python;
mod rust;
mod samples;
mod typescript;
mod words;

use crate::file_kind::FileKind;
use crate::language::Language::{Dart, Python, Rust, Tsx, TypeScript};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use binding::Binding;

const SCRIPT_NAMES: &[&str] = &["identifier", "property_identifier", "private_property_identifier"];
const RUST_NAMES: &[&str] = &["identifier", "field_identifier"];

pub const VAGUE_NAMES: Rule = Rule {
    id: "no-vague-names",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "vague or shortened name", many: "vague or shortened names" },
    why: "a name such as data, tmp or err sends the reader elsewhere to learn what the value is",
    instead: "name what the value is in domain words, written out in full (parsedInvoice, error, previousEntry); \
              i and j pass only as for-loop counters, _ as a discard, and destructured names keep their source's words",
    checks: &[
        Check::Nodes { languages: &[TypeScript, Tsx], node_kinds: SCRIPT_NAMES, counts: |name| holds(typescript::binding_at(name), Binding::is_vague) },
        Check::Nodes { languages: &[Python], node_kinds: &["identifier"], counts: |name| holds(python::binding_at(name), Binding::is_vague) },
        Check::Nodes { languages: &[Rust], node_kinds: RUST_NAMES, counts: |name| holds(rust::binding_at(name), Binding::is_vague) },
        Check::Text { languages: &[Dart], offsets: |masked| dart::offsets_of(masked, |binding| binding.is_vague()) },
    ],
    rewrites: samples::VAGUE_REWRITES,
    passing: samples::NAMED,
};

pub const BOOLEAN_NAMES: Rule = Rule {
    id: "booleans-assert",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "boolean whose name asserts nothing", many: "booleans whose names assert nothing" },
    why: "a condition reads as a sentence only when the name says what is true",
    instead: "start the name with is, has, can or should (isSettled, has_owner), or with a verb that states the fact (crossesPage)",
    checks: &[
        Check::Nodes { languages: &[TypeScript, Tsx], node_kinds: SCRIPT_NAMES, counts: |name| holds(typescript::binding_at(name), Binding::hides_its_truth) },
        Check::Nodes { languages: &[Python], node_kinds: &["identifier"], counts: |name| holds(python::binding_at(name), Binding::hides_its_truth) },
        Check::Nodes { languages: &[Rust], node_kinds: RUST_NAMES, counts: |name| holds(rust::binding_at(name), Binding::hides_its_truth) },
        Check::Text { languages: &[Dart], offsets: |masked| dart::offsets_of(masked, |binding| binding.hides_its_truth()) },
    ],
    rewrites: samples::BOOLEAN_REWRITES,
    passing: samples::ASSERTING,
};

pub const DURATION_NAMES: Rule = Rule {
    id: "durations-name-their-unit",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "duration without its unit", many: "durations without their unit" },
    why: "a caller who guesses seconds for milliseconds is wrong by a thousand, and nothing fails",
    instead: "end the name in its unit (timeoutMs, delay_seconds)",
    checks: &[
        Check::Nodes { languages: &[TypeScript, Tsx], node_kinds: SCRIPT_NAMES, counts: |name| holds(typescript::binding_at(name), Binding::hides_its_unit) },
        Check::Nodes { languages: &[Python], node_kinds: &["identifier"], counts: |name| holds(python::binding_at(name), Binding::hides_its_unit) },
        Check::Nodes { languages: &[Rust], node_kinds: RUST_NAMES, counts: |name| holds(rust::binding_at(name), Binding::hides_its_unit) },
        Check::Text { languages: &[Dart], offsets: |masked| dart::offsets_of(masked, |binding| binding.hides_its_unit()) },
    ],
    rewrites: samples::DURATION_REWRITES,
    passing: samples::MEASURED,
};

fn holds<'source>(binding: Option<Binding<'source>>, is_refused: fn(&Binding<'source>) -> bool) -> bool {
    binding.is_some_and(|known| is_refused(&known))
}
