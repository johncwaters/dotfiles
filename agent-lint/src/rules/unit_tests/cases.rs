use crate::language::Language::{self, C, CSharp, Dart, GdScript, Go, Groovy, Java, Kotlin, Php, Python, Ruby, Rust, Scala, Swift, Tsx, TypeScript};
use crate::language::{file_name_of, is_test_file};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use std::collections::HashSet;
use std::ops::Range;

const DEFINING_WORDS: [&str; 3] = ["function", "void", "def"];

static SCRIPT_CASE: Pattern = Pattern::new(concat!(
    r"(?:^|[^\w$.])(?:(?:[xf]?it|x?test|specify|Deno\.test)(?:\.(?:only|skip|concurrent|sequential|serial|failing|fails|skipIf|runIf|if|each|for|effect|live|scoped|prop)\b)*|t\.test)",
    r"(?:<(?![\s=])(?:(?!&&|\|\|)[^();=]){0,200}>)?(?:\s*(?:\.each|\.for)?[\s_]*)\(",
));
static PYTHON_CASE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:async[ \t]+)?def[ \t]+test(?:_\w*|[A-Z]\w*)[ \t]*\(");
static PYTHON_UNMARKED_CASE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:async[ \t]+)?def[ \t]+test[a-z0-9]\w*[ \t]*\(");
static PYTHON_FIXTURE: Pattern = Pattern::new(r"(?m)^[ \t]*@(?:\w+\.)*(?:\w*_)?fixture\b[^\n]*\n(?:(?![ \t]*(?:async[ \t]+)?(?:def|class)\b)[^\n]*\n){0,40}[ \t]*(?:async[ \t]+)?def[ \t]+\w+[ \t]*\(");
static RUST_CASE: Pattern = Pattern::new(r"#\[\s*(?:\w+::)*(?:test|rstest|wasm_bindgen_test|quickcheck)\b[^\]]*\]");
static RUST_CASE_TABLE: Pattern = Pattern::new(r"#\[\s*(?:\w+::)*test_(?:case|matrix)\b(?:[^\[\]]|\[[^\[\]]*\])*\](?=\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\b)");
static GO_CASE: Pattern = Pattern::new(r"(?m)^func\s+(?:\(\s*\w+\s+\*?\w+\s*\)\s*)?(?:Test[A-Z_0-9]\w*\s*\(\s*(?:\w+\s+\*testing\.T)?\s*\)|Fuzz\w+\s*\(\s*\w+\s+\*testing\.F\s*\))");
static JAVA_CASE: Pattern = Pattern::new(r"@(?:Test|ParameterizedTest|RepeatedTest|TestFactory|TestTemplate|Property)\b");
static KOTLIN_CASE: Pattern = Pattern::new(r"@(?:Test|ParameterizedTest|RepeatedTest|TestFactory)\b|(?:^|[^\w$.@])(?:test|it|should|scenario)\s*\(");
static SCALA_CASE: Pattern = Pattern::new(r"@Test\b|(?:^|[^\w$.@])(?:test|it|scenario)\s*\(|\bin\s*\{");
static GROOVY_CASE: Pattern = Pattern::new(r"@Test\b|\bdef\s+['\x22_]+\s*\(\s*\)");
static CSHARP_CASE: Pattern = Pattern::new(r"\[\s*(?:Fact|Theory|Test|TestMethod|DataTestMethod)\b");
static SWIFT_CASE: Pattern = Pattern::new(r"\bfunc\s+test\w*\s*\(\s*\)|@Test\b");
static DART_CASE: Pattern = Pattern::new(r"(?:^|[^\w$.])(?:test|testWidgets|testGoldens|testWithGame|testWithFlameGame|blocTest)\s*(?:<[^()]{0,120}>)?\s*\(");
static PHP_CASE: Pattern = Pattern::new(r"\bfunction\s+test\w*\s*\(|#\[\s*Test\b|(?:^|[^\w$>:])(?:it|test)\s*\(");
static RUBY_CASE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:it|specify|test|scenario)[ \t(]+['\x22_]|(?:it|specify)[ \t]*\{|def[ \t]+test_\w+)");
static GDSCRIPT_CASE: Pattern = Pattern::new(r"(?m)^[ \t]*func[ \t]+test_\w*[ \t]*\(");
static C_CASE: Pattern = Pattern::new(r"(?m)^[ \t]*(?:(?:TYPED_)?TEST(?:_[FP])?|TEST_CASE(?:_METHOD)?|SCENARIO|BOOST_(?:AUTO|FIXTURE|DATA)_TEST_CASE)[ \t]*\(");

fn case_of(language: Language) -> Option<&'static Pattern> {
    match language {
        TypeScript | Tsx => Some(&SCRIPT_CASE),
        Python => Some(&PYTHON_CASE),
        Rust => Some(&RUST_CASE),
        Go => Some(&GO_CASE),
        Java => Some(&JAVA_CASE),
        Kotlin => Some(&KOTLIN_CASE),
        Scala => Some(&SCALA_CASE),
        Groovy => Some(&GROOVY_CASE),
        CSharp => Some(&CSHARP_CASE),
        Swift => Some(&SWIFT_CASE),
        Dart => Some(&DART_CASE),
        Php => Some(&PHP_CASE),
        Ruby => Some(&RUBY_CASE),
        GdScript => Some(&GDSCRIPT_CASE),
        C => Some(&C_CASE),
        _ => None,
    }
}

fn defines_a_helper(text_before: &str) -> bool {
    DEFINING_WORDS.iter().any(|word| text_before.trim_end().ends_with(word))
}

fn python_cases(masked: &MaskedText) -> Vec<Range<usize>> {
    let fixtures: HashSet<usize> = PYTHON_FIXTURE.ranges_in(&masked.code).into_iter().map(|found| found.end).collect();
    let path = masked.file_kinds.path();
    let is_collected = path.is_empty() || is_test_file(file_name_of(path));
    let unmarked = if is_collected { PYTHON_UNMARKED_CASE.ranges_in(&masked.code) } else { Vec::new() };
    PYTHON_CASE.ranges_in(&masked.code).into_iter().chain(unmarked).filter(|found| !fixtures.contains(&found.end)).collect()
}

fn script_cases(masked: &MaskedText, case: &Pattern) -> Vec<Range<usize>> {
    case.ranges_in(&masked.code).into_iter().filter(|found| !defines_a_helper(&masked.code[..found.start])).collect()
}

pub fn cases_in(masked: &MaskedText) -> Vec<usize> {
    let Some(case) = case_of(masked.language) else {
        return Vec::new();
    };
    let cases = match masked.language {
        Python => python_cases(masked),
        Rust => case.ranges_in(&masked.code).into_iter().chain(RUST_CASE_TABLE.ranges_in(&masked.code)).collect(),
        TypeScript | Tsx | Dart => script_cases(masked, case),
        _ => case.ranges_in(&masked.code),
    };
    cases.into_iter().map(|found| found.end - 1).collect()
}
