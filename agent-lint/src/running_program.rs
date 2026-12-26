mod blocks;
mod evidence;
mod go_helpers;
mod helpers;
mod imports;
mod python_helpers;
mod python_names;
mod script_modules;
mod source;

use crate::file_kind::{FileKind, FileKinds};
use crate::generated::path_in_repository;
use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Php, Python, Ruby, Rust, Scala, Swift, Tsx, TypeScript};
use crate::pattern::Pattern;
use evidence::shows_a_running_program;
use helpers::is_shown_by_a_helper;
use source::Source;
use std::path::Path;

static NAMED_FOR_THE_WHOLE_PROGRAM: Pattern = Pattern::new(concat!(
    r"(?i)(?:^|[/._-])(?:e2e|end[_-]?to[_-]?end|integration(?:[_-]?tests?)?)(?:[/._-]|$)",
    r"|(?:^|/)androidtest/|uitests?(?:[/.]|$)",
    r"|(?-i:(?:E2E|EndToEnd)(?:Tests?|Spec)?\.|Integration(?:Tests?|Spec)(?:[/.]|$)|[a-z0-9]IT\.(?:java|kt|scala|groovy)$)",
));

static SCRIPT_RUNNER: Pattern = Pattern::new(r#"['"](?:vitest|node:test|bun:test|@jest/globals|mocha|ava|tap|uvu|@playwright/test)['"]"#);
static PYTHON_RUNNER: Pattern = Pattern::new(r"\b(?:import|from)\s+(?:pytest|unittest)\b");
static RUST_RUNNER: Pattern = Pattern::new(r"\b(?:r?s?test|quickcheck)\b");
static GO_RUNNER: Pattern = Pattern::new(r"\*testing\.");
static JVM_RUNNER: Pattern = Pattern::new(r"\b(?:org\.junit|junit\.framework|kotlin\.test|io\.kotest|org\.testng|org\.scalatest|munit|spock)\b");
static CSHARP_RUNNER: Pattern = Pattern::new(r"\b(?:Xunit|NUnit|TestTools\.UnitTesting)\b");
static SWIFT_RUNNER: Pattern = Pattern::new(r"\bimport\s+(?:XCTest|Testing)\b");
static DART_RUNNER: Pattern = Pattern::new(r"package:(?:test|flutter_test|integration_test|patrol)/");
static PHP_RUNNER: Pattern = Pattern::new(r"\bPHPUnit\b");
static RUBY_RUNNER: Pattern = Pattern::new(r#"\brequire\s+['"](?:minitest|rspec|test/unit)"#);
static GDSCRIPT_RUNNER: Pattern = Pattern::new(r"\bextends\s+(?:GutTest|GdUnitTestSuite)\b");
static C_RUNNER: Pattern = Pattern::new(r"#\s*include\s*[<\x22][^>\x22\n]*(?:gtest|catch2|doctest|boost/test)");

fn runner_of(language: Language) -> Option<&'static Pattern> {
    match language {
        TypeScript | Tsx => Some(&SCRIPT_RUNNER),
        Python => Some(&PYTHON_RUNNER),
        Rust => Some(&RUST_RUNNER),
        Go => Some(&GO_RUNNER),
        Java | Kotlin | Scala | Groovy => Some(&JVM_RUNNER),
        CSharp => Some(&CSHARP_RUNNER),
        Swift => Some(&SWIFT_RUNNER),
        Dart => Some(&DART_RUNNER),
        Php => Some(&PHP_RUNNER),
        Ruby => Some(&RUBY_RUNNER),
        GdScript => Some(&GDSCRIPT_RUNNER),
        C => Some(&C_RUNNER),
        _ => None,
    }
}

pub fn may_hold_tests(kinds: &FileKinds, language: Language, text: &str) -> bool {
    runner_of(language).is_some_and(|runner| kinds.path().is_empty() || kinds.include(FileKind::Test) || runner.matches(text))
}

fn is_a_crate_level_test(full_path: &str, path: &str) -> bool {
    let is_above_the_sources = || path.split('/').take_while(|folder| *folder != "src").any(|folder| folder == "tests");
    let is_beside_a_manifest = |folder: &Path| folder.ends_with("tests") && folder.with_file_name("Cargo.toml").is_file();
    is_above_the_sources() || Path::new(full_path).ancestors().skip(1).any(is_beside_a_manifest)
}

pub fn is_driven_by(kinds: &FileKinds, language: Language, text: &str) -> bool {
    if !may_hold_tests(kinds, language, text) {
        return false;
    }
    let path = path_in_repository(kinds.path()).unwrap_or(kinds.path());
    if NAMED_FOR_THE_WHOLE_PROGRAM.matches(path) || language == Rust && is_a_crate_level_test(kinds.path(), path) {
        return true;
    }
    let source = Source::read(text, language);
    shows_a_running_program(language, &source) || is_shown_by_a_helper(kinds.path(), language, &source)
}
