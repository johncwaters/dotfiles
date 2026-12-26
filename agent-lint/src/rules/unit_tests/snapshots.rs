use crate::language::Language::{CSharp, Go, Java, Kotlin, Php, Python, Ruby, Rust, Swift, Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::{ceil_boundary, floor_boundary};
use std::ops::Range;

const MAX_BYTES_AROUND: usize = 400;

static SCRIPT_SNAPSHOT: Pattern = Pattern::new(r"\.(?:toMatch\w*Snapshot|toThrowErrorMatching\w*Snapshot|matchSnapshot)\s*\(|\bassert\.(?:snapshot|fileSnapshot)\s*\(|(?:^|[^\w$.])t\.snapshot\s*\(");
static PYTHON_SNAPSHOT: Pattern = Pattern::new(r"(?<!def )\bassert(?:_snapshot|Snapshot|\w*[mM]atch\w*[sS]napshot)\s*\(|\bsnapshot\.assert_match\w*\s*\(");
static PYTHON_COMPARISON: Pattern = Pattern::new(r"==\s*snapshot\b(?!\s*[.\[])|(?<![\w.])snapshot(?:\([^()]*\))?\s*==");
static PYTHON_SIGNATURE: Pattern = Pattern::new(r"\bdef\s+\w+\s*\(([^)]*)\)");
static GIVEN_SNAPSHOT: Pattern = Pattern::new(r"(?:^|,)\s*snapshot\s*(?:[:=,]|$)");
static PYTHON_OWN_FIXTURE: Pattern = Pattern::new(r"\bdef\s+snapshot\s*\((?![^)]*\bsnapshot\b)");
static INLINE_SNAPSHOT: Pattern = Pattern::new(r"\bfrom\s+inline_snapshot\s+import\b");
static RUST_SNAPSHOT: Pattern = Pattern::new(r"\bassert_(?:\w+_)?snapshot!");
static GO_SNAPSHOT: Pattern = Pattern::new(r"\b(?:snaps\.Match\w*|cupaloy\.\w+|autogold\.\w+)\(");
static PHP_SNAPSHOT: Pattern = Pattern::new(r"->(?:assertMatches\w*Snapshot|toMatch\w*Snapshot)\s*\(");
static RUBY_SNAPSHOT: Pattern = Pattern::new(r"\bmatch_(?:\w+_)?snapshot\b");
static NAMED_SNAPSHOT: Pattern = Pattern::new(r"\bassert(?:Inline)?Snapshots?\s*\(|\bassert\w*Match\w*Snapshot\w*\s*\(|\bVerifier\.Verify\w*\(");
static VERIFIED_SNAPSHOT: Pattern = Pattern::new(r"\bVerifier\.Verify\w*\(|(?:^|[^\w.])Verify(?:Json|Xml|File)?\(");
static VERIFYING_LIBRARY: Pattern = Pattern::new(r"\b(?:VerifyXunit|VerifyNUnit|VerifyMSTest|VerifyTUnit|VerifyTests|UsesVerify)\b");
static PICTURE: Pattern = Pattern::new(r"(?i)toMatch\w*Image|screenshot|\.(?:png|jpe?g|webp|gif)\b|\bas:\s*\.(?:\w+\.)*\w*image\b");

fn snapshot_of(masked: &MaskedText) -> Option<&'static Pattern> {
    match masked.language {
        TypeScript | Tsx => Some(&SCRIPT_SNAPSHOT),
        Python => Some(&PYTHON_SNAPSHOT),
        Rust => Some(&RUST_SNAPSHOT),
        Go => Some(&GO_SNAPSHOT),
        Php => Some(&PHP_SNAPSHOT),
        Ruby => Some(&RUBY_SNAPSHOT),
        CSharp if VERIFYING_LIBRARY.matches(&masked.code) => Some(&VERIFIED_SNAPSHOT),
        Swift | Java | Kotlin | CSharp => Some(&NAMED_SNAPSHOT),
        _ => None,
    }
}

fn python_comparisons(code: &str) -> Vec<Range<usize>> {
    let comparisons = PYTHON_COMPARISON.ranges_in(code);
    if comparisons.is_empty() || PYTHON_OWN_FIXTURE.matches(code) {
        return Vec::new();
    }
    let signatures = PYTHON_SIGNATURE.captures_in(code);
    let is_inline = INLINE_SNAPSHOT.matches(code);
    let is_given = |offset: usize| {
        let around = signatures.partition_point(|signature| signature.range.start < offset).checked_sub(1).map(|index| &signatures[index]);
        around.is_some_and(|signature| GIVEN_SNAPSHOT.matches(signature.group(1)))
    };
    comparisons.into_iter().filter(|found| is_inline || is_given(found.start)).collect()
}

fn end_of_call(code: &str, call: &Range<usize>) -> usize {
    let limit = ceil_boundary(code, code.len().min(call.end + MAX_BYTES_AROUND));
    let mut open_count = usize::from(code[..call.end].ends_with('('));
    for (offset, byte) in code[call.end..limit].bytes().enumerate() {
        match byte {
            b'(' => open_count += 1,
            b')' => open_count = open_count.saturating_sub(1),
            _ => {}
        }
        if open_count == 0 && matches!(byte, b')' | b'\n') {
            return call.end + offset;
        }
    }
    limit
}

fn compares_a_picture(masked: &MaskedText, call: &Range<usize>) -> bool {
    let nearby = floor_boundary(&masked.code, call.start.saturating_sub(MAX_BYTES_AROUND));
    let line_start = masked.code[..call.start].rfind('\n').map_or(0, |newline| newline + 1);
    let expected = masked.code[nearby..call.start].rfind("expect(").map(|start| nearby + start);
    let start = expected.unwrap_or(line_start.max(nearby));
    PICTURE.matches(&masked.text[start..end_of_call(&masked.code, call)])
}

pub fn snapshots_in(masked: &MaskedText) -> Vec<usize> {
    let mut snapshots = snapshot_of(masked).map(|snapshot| snapshot.ranges_in(&masked.code)).unwrap_or_default();
    if masked.language == Python {
        snapshots.extend(python_comparisons(&masked.code));
    }
    snapshots.into_iter().filter(|found| !compares_a_picture(masked, found)).map(|found| found.end - 1).collect()
}
