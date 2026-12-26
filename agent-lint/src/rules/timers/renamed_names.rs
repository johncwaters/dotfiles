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
static GO_PACKAGES: [RenamedPackage; 1] = [RenamedPackage {
    import: Pattern::new(r#"(?m)^[ \t]*(?:import[ \t]*(?:\([ \t]*)?)?(?!time\b)(\w+)[ \t]+["`]time["`]"#),
    uses: Pattern::new(r"(?<![\w.])(\w+)\.(?:Sleep|After|AfterFunc|NewTimer|NewTicker|Tick)\("),
}];
static DART_PACKAGES: [RenamedPackage; 1] =
    [RenamedPackage { import: Pattern::new(r#"\bimport\s+['"]dart:async['"]\s+as\s+(?!async\b)(\w+)"#), uses: Pattern::new(r"(?<![\w.])(\w+)\.Timer(?:\.periodic)?\(") }];
static KOTLIN_IMPORTS: [RenamedImport; 1] =
    [RenamedImport { statement: Pattern::new(r"(?m)^[ \t]*import[ \t]+[^\n]*"), renamed: Pattern::new(r"\.(?:sleep|delay)[ \t]+as[ \t]+(?!(?:sleep|delay)\b)\w+") }];

const PYTHON_SLEEP_MODULES: [&str; 4] = ["time", "asyncio", "anyio", "trio"];
static PYTHON_MODULE_ALIAS: Pattern = Pattern::new(r"(?m)^[ \t]*import[ \t]+(?:[^\n]*,[ \t]*)?(?:time|asyncio|anyio|trio)[ \t]+as[ \t]+(\w+)");
static PYTHON_FROM_SLEEP: Pattern = Pattern::new(r"(?m)^[ \t]*from[ \t]+(?:time|asyncio|anyio|trio)[ \t]+import[ \t]*(?:\([^()]*\bsleep\b[^()]*\)|[^\n(#]*\bsleep\b)");
static PYTHON_LOCAL_SLEEP_ALIAS: Pattern =
    Pattern::new(r"(?m)^[ \t]*(?!sleep\b)(?>([a-zA-Z_]\w*))(?:[ \t]*:[ \t]*[^=\n]{1,120})?[ \t]*=[ \t]*(?:\([ \t]*(?:([a-zA-Z_]\w*)\.)?sleep[ \t]*\)|(?:([a-zA-Z_]\w*)\.)?sleep\b(?!\s*[.(,)]))");
static PYTHON_WALRUS_SLEEP_ALIAS: Pattern = Pattern::new(r"(?<![\w.])(?!sleep\b)(?>([a-zA-Z_]\w*))[ \t]*:=[ \t]*\(?[ \t]*(?:([a-zA-Z_]\w*)\.)?sleep\b(?!\s*[.(])");
static GO_DOT_TIME: Pattern = Pattern::new(r#"(?m)^[ \t]*(?:import[ \t]*(?:\([ \t]*)?)?\.[ \t]+["`]time["`]"#);
static GO_DOT_USES: Pattern = Pattern::new(r"(?<![\w.])(?:Sleep|After|AfterFunc|NewTimer|NewTicker|Tick)\(");
static GO_LOCAL_TIMER_ALIAS: Pattern = Pattern::new(r"(?<![\w.])(?>([a-zA-Z_]\w*))[ \t]*:?=[ \t]*([a-zA-Z_]\w*)\.(?:Sleep|After|AfterFunc|NewTimer|NewTicker|Tick)\b(?!\s*\()");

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

fn python_sleep_aliases_in(masked: &MaskedText) -> Vec<usize> {
    if !masked.text.contains("sleep") {
        return Vec::new();
    }
    let mut modules: Vec<&str> = PYTHON_SLEEP_MODULES.to_vec();
    modules.extend(PYTHON_MODULE_ALIAS.captures_in(&masked.code).into_iter().map(|found| found.group(1)));
    let has_from_sleep = PYTHON_FROM_SLEEP.matches(&masked.code);
    let matches_module = |module: &str| if module.is_empty() { has_from_sleep } else { modules.contains(&module) };
    let mut offsets: Vec<usize> = PYTHON_LOCAL_SLEEP_ALIAS
        .captures_in(&masked.code)
        .into_iter()
        .filter(|found| {
            let module = if found.group(2).is_empty() { found.group(3) } else { found.group(2) };
            matches_module(module)
        })
        .map(|found| found.range.start)
        .collect();
    offsets.extend(PYTHON_WALRUS_SLEEP_ALIAS.captures_in(&masked.code).into_iter().filter(|found| matches_module(found.group(2))).map(|found| found.range.start));
    offsets
}

fn go_timer_aliases_in(masked: &MaskedText) -> Vec<usize> {
    if !masked.text.contains("time") {
        return Vec::new();
    }
    let is_code = |start: usize| masked.code[start..].trim_start().chars().next() == masked.text[start..].trim_start().chars().next();
    let mut packages: Vec<&str> = vec!["time"];
    packages.extend(GO_PACKAGES[0].import.captures_in(masked.text).into_iter().filter(|found| is_code(found.range.start)).map(|found| found.group(1)));
    let mut offsets: Vec<usize> = GO_LOCAL_TIMER_ALIAS.captures_in(&masked.code).into_iter().filter(|found| packages.contains(&found.group(2))).map(|found| found.range.start).collect();
    if GO_DOT_TIME.ranges_in(masked.text).into_iter().any(|found| is_code(found.start)) {
        offsets.extend(GO_DOT_USES.ranges_in(&masked.code).into_iter().map(|found| found.start));
    }
    offsets
}

pub fn renamed_names_in(masked: &MaskedText) -> Vec<usize> {
    if matches!(masked.language, Language::TypeScript | Language::Tsx) {
        return renamed_timers_in(masked);
    }
    let (imports, packages) = renames_of(masked.language);
    let renamed_imports = imports.iter().flat_map(|import| import.offsets_in(&masked.code));
    let mut offsets: Vec<usize> = renamed_imports.chain(packages.iter().flat_map(|package| package.offsets_in(masked.text, &masked.code))).collect();
    if masked.language == Language::Python {
        offsets.extend(python_sleep_aliases_in(masked));
    }
    if masked.language == Language::Go {
        offsets.extend(go_timer_aliases_in(masked));
    }
    offsets
}
