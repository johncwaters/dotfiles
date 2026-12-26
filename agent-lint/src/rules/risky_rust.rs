use crate::file_kind::FileKind;
use crate::language::Language::Rust;
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::masked::MaskedText;

pub const RISKY_RUST: Rule = Rule {
    id: "no-risky-rust",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "unsafe block, macro definition, unbounded channel, or deliberate leak", many: "unsafe blocks, macro definitions, unbounded channels, or deliberate leaks" },
    why: "each one gives up a guarantee the compiler or a bound would have kept",
    instead: "use the safe API or a maintained crate that wraps it, write a function or a generic in place of macro_rules!, give the channel a capacity, and let ownership drop the value",
    checks: &[Check::Text { languages: &[Rust], offsets: risks_in }],
    rewrites: &[Rewrite {
        languages: &[Rust],
        refused: "fn open() {\n    let (sender, receiver) = mpsc::unbounded_channel();\n    serve(sender, receiver);\n}",
        write: "fn open() {\n    let (sender, receiver) = mpsc::channel(QUEUE_CAPACITY);\n    serve(sender, receiver);\n}",
    }],
    passing: &[
        Passing { languages: &[Rust], code: "#![forbid(unsafe_code)]\nfn open() {\n    let cache: LruCache<u32, u32> = LruCache::unbounded();\n}" },
        Passing { languages: &[Rust], code: "fn price(price_of: fn(&Card) -> u32) {\n    drop(price_of);\n}" },
    ],
};

static RISK: Pattern = Pattern::new(concat!(
    r"\bunsafe(?:\s*\{|\s+(?:fn|impl|trait|extern)\b)|\bmacro_rules!|\bmpsc::channel(?:::<[^()]{0,200}>)?\(\s*\)|(?<!fn )\bunbounded_channel(?:::<[^()]{0,200}>)?\(",
    r"|(?:\b(?:mpsc|\w*channel|flume|kanal)::|(?<![\w:.])(?<!fn ))unbounded(?:::<[^()]{0,200}>)?\(",
    r"|\bmem::forget\(|\bManuallyDrop::new\(|\b(?:Box|Vec|String)::leak\(|\.leak\(\s*\)",
));

fn risks_in(masked: &MaskedText) -> Vec<usize> {
    RISK.ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect()
}
