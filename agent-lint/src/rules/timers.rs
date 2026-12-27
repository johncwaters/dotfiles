mod calls;
mod clock_loops;
mod go_select;
mod go_tree;
mod lengths;
mod python_tree;
mod renamed_names;
mod rust_tree;
mod samples;
mod scopes;
mod script_imports;
mod script_tree;
mod shell_sleeps;
mod shell_words;
mod syntax;

use crate::file_kind::FileKind;
use crate::language::Language::{C, CSharp, Dart, GdScript, Go, Java, Kotlin, Python, Ruby, Rust, Shell, Swift, Tsx, TypeScript, WorkflowStep};
use crate::rule::{Check, Counted, Counting, Rule, Stage};
use crate::source::masked::MaskedText;
use calls::is_refused_timer_with;
use clock_loops::clock_loops_in;
use lengths::{constant_names_in, gdscript_bindings_in};
use renamed_names::renamed_names_in;
use script_imports::renamed_sleeps_in;
use shell_sleeps::shell_sleeps_in;
use syntax::{TimerSyntax, syntax_of};

pub const TIMERS: Rule = Rule {
    id: "no-timers",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "timer, constant sleep, or loop that reads the clock", many: "timers, constant sleeps, or loops that read the clock" },
    why: "each guesses when something happens and breaks when the guess is wrong",
    instead: concat!(
        "await the event itself: the promise the operation returns, an emitted event, a file watch, transitionend, a process exit, or in a test a recorded call resolving a deferred; ",
        "to bound an outside call, pass it a deadline: AbortSignal.timeout, a client's timeout option, asyncio.timeout, or timeout(1); ",
        "to retry one, cap the attempts and await a length the other side or a backoff sets; ",
        "import a timer under its own name, so its length can be read; ",
        "a schedule nothing emits, such as a heartbeat, belongs to the platform's scheduler, and with none, stop and report it"
    ),
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: script_tree::script_timers_in },
        Check::Tree { languages: &[Python], offsets: python_tree::python_timers_in },
        Check::Tree { languages: &[Rust], offsets: rust_tree::rust_timers_in },
        Check::Tree { languages: &[Go], offsets: go_tree::go_timers_in },
        Check::Text { languages: &[Java, C, CSharp, Swift, Kotlin, Dart, GdScript, Ruby, Shell, WorkflowStep], offsets: timers_in },
    ],
    rewrites: samples::REWRITES,
    passing: samples::PASSING,
};

const LINE_JOIN: &str = "\\\n";

pub(super) fn starts_of_timers_scoped(code: &str, syntax: &TimerSyntax, is_constant: impl Fn(&str, usize) -> bool) -> Vec<usize> {
    let imported = syntax.imported_timers.iter().filter(|(import, _)| import.matches(code)).map(|(_, calls)| calls);
    let timers = syntax.timers.iter().chain(imported).flat_map(|pattern| pattern.ranges_in(code));
    let refused_timers = timers.filter(|call| !syntax.is_script || is_refused_timer_with(code, call, &|name| is_constant(name, call.start))).map(|call| call.start);
    let renamed_sleeps = if syntax.is_script { renamed_sleeps_in(code) } else { Vec::new() };
    let sleeps = syntax.sleeps.iter().flat_map(|pattern| pattern.captures_in(code)).chain(renamed_sleeps);
    let constant_sleeps = sleeps
        .filter(|call| !(syntax.is_script && lengths::is_unawaited_delay(code, call)) && lengths::is_constant_sleep_with(code, call, &|name| is_constant(name, call.range.start)))
        .map(|call| call.range.start);
    refused_timers.chain(constant_sleeps).collect()
}

fn starts_of_timers(code: &str, language: crate::language::Language, syntax: &TimerSyntax) -> Vec<usize> {
    if language == GdScript {
        let bindings = gdscript_bindings_in(code);
        return starts_of_timers_scoped(code, syntax, |name, offset| bindings.is_active_at(name, offset, scopes::SameScope::Conservative));
    }
    let constant_names = constant_names_in(code);
    starts_of_timers_scoped(code, syntax, |name, _| constant_names.contains(name))
}

fn timers_in(masked: &MaskedText) -> Vec<usize> {
    if !masked.language.is_shell() || !masked.text.contains(LINE_JOIN) {
        return offsets_in(masked);
    }
    let joined = masked.text.replace(LINE_JOIN, "  ");
    offsets_in(&MaskedText::read(&joined, masked.language, masked.file_kinds))
}

fn offsets_in(masked: &MaskedText) -> Vec<usize> {
    let Some(syntax) = syntax_of(masked.language) else {
        return Vec::new();
    };
    let mut offsets = if masked.language.is_shell() { shell_sleeps_in(masked) } else { starts_of_timers(&masked.code, masked.language, syntax) };
    offsets.extend(clock_loops_in(masked, syntax));
    offsets.extend(renamed_names_in(masked));
    offsets.sort_unstable();
    offsets
}
