use crate::file_kind::FileKind;
use crate::language::Language::Rust;
use crate::pattern::Pattern;
use crate::renames::{RenamedImport, RenamedPackage};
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
    rewrites: &[
        Rewrite {
            languages: &[Rust],
            refused: "fn open() {\n    let (sender, receiver) = mpsc::unbounded_channel();\n    serve(sender, receiver);\n}",
            write: "fn open() {\n    let (sender, receiver) = mpsc::channel(QUEUE_CAPACITY);\n    serve(sender, receiver);\n}",
        },
        Rewrite { languages: &[Rust], refused: "use std::mem::{forget, swap};", write: "use std::mem::swap;" },
        Rewrite { languages: &[Rust], refused: "use std::sync::mpsc::{Sender, channel};", write: "use std::sync::mpsc::{SyncSender, sync_channel};" },
        Rewrite { languages: &[Rust], refused: "use tokio::sync::mpsc::unbounded_channel as open;", write: "use tokio::sync::mpsc::channel as open;" },
        Rewrite {
            languages: &[Rust],
            refused: "use std::mem as memory;\nfn keep(card: Card) {\n    memory::forget(card);\n}",
            write: "use std::mem as memory;\nfn keep(card: Card) {\n    memory::drop(card);\n}",
        },
    ],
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

static RISKY_IMPORTS: [RenamedImport; 3] = [
    RenamedImport { statement: Pattern::new(r"\buse\s[^;]{0,500}\bmem::[^;]{0,1000};"), renamed: Pattern::new(r"\bforget\b") },
    RenamedImport { statement: Pattern::new(r"\buse\s[^;]{0,500}\bstd::(?:(?!\btokio::)[^;]){0,500}\bmpsc::[^;]{0,1000};"), renamed: Pattern::new(r"\bchannel\b(?!::)") },
    RenamedImport { statement: Pattern::new(r"\buse\s[^;]{0,2000};"), renamed: Pattern::new(r"\b(?:unbounded(?:_channel)?|ManuallyDrop)\s+as\s+(?!(?:unbounded(?:_channel)?|ManuallyDrop|_)\b)\w+") },
];
static RISKY_MODULES: [RenamedPackage; 2] = [
    RenamedPackage { import: Pattern::new(r"\bmem(?:::\{\s*self)?\s+as\s+(\w+)"), uses: Pattern::new(r"\b(\w+)::forget\(") },
    RenamedPackage { import: Pattern::new(r"\bmpsc(?:::\{\s*self)?\s+as\s+(\w+)"), uses: Pattern::new(r"\b(\w+)::channel(?:::<[^()]{0,200}>)?\(\s*\)") },
];

fn risks_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets: Vec<usize> = RISK.ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    offsets.extend(RISKY_IMPORTS.iter().flat_map(|import| import.offsets_in(&masked.code)));
    offsets.extend(RISKY_MODULES.iter().flat_map(|module| module.offsets_in(masked.text, &masked.code)));
    offsets.sort_unstable();
    offsets
}
