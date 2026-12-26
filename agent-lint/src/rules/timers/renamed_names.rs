use super::script_imports::renamed_timers_in;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::renames::{RenamedImport, RenamedPackage};
use crate::source::masked::MaskedText;

static PYTHON_IMPORTS: [RenamedImport; 2] = [
    RenamedImport { statement: Pattern::new(r"(?m)^[ \t]*from[ \t]+[\w.]+[ \t]+import[ \t]*(?:\([^()]*\)|[^\n(]*)"), renamed: Pattern::new(r"\bsleep[ \t]+as[ \t]+(?!sleep\b)\w+") },
    RenamedImport { statement: Pattern::new(r"(?m)^[ \t]*from[ \t]+threading[ \t]+import[ \t]*(?:\([^()]*\)|[^\n(]*)"), renamed: Pattern::new(r"\bTimer[ \t]+as[ \t]+(?!Timer\b)\w+") },
];
static PYTHON_PACKAGES: [RenamedPackage; 1] =
    [RenamedPackage { import: Pattern::new(r"(?m)^[ \t]*import[ \t]+(?:[^\n]*,[ \t]*)?threading[ \t]+as[ \t]+(\w+)"), uses: Pattern::new(r"(?<![\w.])(\w+)\.Timer\(") }];
static RUST_IMPORTS: [RenamedImport; 2] = [
    RenamedImport { statement: Pattern::new(r"\buse\s[^;]{0,2000};"), renamed: Pattern::new(r"\bsleep(?:_until)?\s+as\s+(?!sleep(?:_until)?\b|_\b)\w+") },
    RenamedImport { statement: Pattern::new(r"\buse\s[^;]{0,500}\btime::[^;]{0,1000};"), renamed: Pattern::new(r"\binterval(?:_at)?\s+as\s+(?!interval(?:_at)?\b|_\b)\w+") },
];
static RUST_PACKAGES: [RenamedPackage; 1] = [RenamedPackage { import: Pattern::new(r"\btime(?:::\{\s*self)?\s+as\s+(\w+)"), uses: Pattern::new(r"(?<![\w:])(\w+)::interval(?:_at)?\(") }];
static GO_PACKAGES: [RenamedPackage; 1] =
    [RenamedPackage { import: Pattern::new(r#"(?m)^[ \t]*(?:import[ \t]+)?(?!time\b)(\w+)[ \t]+"time""#), uses: Pattern::new(r"(?<![\w.])(\w+)\.(?:Sleep|After|AfterFunc|NewTicker|Tick)\(") }];
static DART_PACKAGES: [RenamedPackage; 1] =
    [RenamedPackage { import: Pattern::new(r#"\bimport\s+['"]dart:async['"]\s+as\s+(?!async\b)(\w+)"#), uses: Pattern::new(r"(?<![\w.])(\w+)\.Timer(?:\.periodic)?\(") }];
static KOTLIN_IMPORTS: [RenamedImport; 1] =
    [RenamedImport { statement: Pattern::new(r"(?m)^[ \t]*import[ \t]+[^\n]*"), renamed: Pattern::new(r"\.(?:sleep|delay)[ \t]+as[ \t]+(?!(?:sleep|delay)\b)\w+") }];

fn renames_of(language: Language) -> (&'static [RenamedImport], &'static [RenamedPackage]) {
    match language {
        Language::Python => (&PYTHON_IMPORTS, &PYTHON_PACKAGES),
        Language::Rust => (&RUST_IMPORTS, &RUST_PACKAGES),
        Language::Go => (&[], &GO_PACKAGES),
        Language::Dart => (&[], &DART_PACKAGES),
        Language::Kotlin => (&KOTLIN_IMPORTS, &[]),
        _ => (&[], &[]),
    }
}

pub fn renamed_names_in(masked: &MaskedText) -> Vec<usize> {
    if matches!(masked.language, Language::TypeScript | Language::Tsx) {
        return renamed_timers_in(masked);
    }
    let (imports, packages) = renames_of(masked.language);
    let renamed_imports = imports.iter().flat_map(|import| import.offsets_in(&masked.code));
    renamed_imports.chain(packages.iter().flat_map(|package| package.offsets_in(masked.text, &masked.code))).collect()
}
