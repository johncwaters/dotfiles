use crate::call_target::rust::{RustTargets, RustUse};
use crate::call_target::{ResolvedCall, Target};
use crate::file_kind::FileKind;
use crate::language::Language::Rust;
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::SyntaxTree;
use std::collections::BTreeSet;

pub const RISKY_RUST: Rule = Rule {
    id: "no-risky-rust",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "unsafe block, macro definition, unbounded channel, or deliberate leak", many: "unsafe blocks, macro definitions, unbounded channels, or deliberate leaks" },
    why: "each one gives up a guarantee the compiler or a bound would have kept",
    instead: "use the safe API or a maintained crate that wraps it, write a function or a generic in place of macro_rules!, give the channel a capacity, and let ownership drop the value",
    checks: &[Check::Tree { languages: &[Rust], offsets: risks_in }],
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
        Passing { languages: &[Rust], code: "use crate::cache::unbounded as open_cache;\nfn open() {\n    let cache = open_cache();\n    drop(cache);\n}" },
    ],
};

static SYNTAX_RISK: Pattern = Pattern::new(r"\bunsafe(?:\s*\{|\s+(?:fn|impl|trait|extern)\b)|\bmacro_rules!|\.leak(?:::<[^>]{0,200}>)?\s*\(\s*\)");
static BARE_LEAK: Pattern = Pattern::new(r"\b(?:mem::forget|ManuallyDrop(?:::<[^>]{0,200}>)?::new|(?:Box|Vec|String)(?:::<[^>]{0,200}>)?::leak)(?:::<[^>]{0,200}>)?\b(?!\s*\()");

fn is_channel_prefix(prefix: &[&str]) -> bool {
    prefix.iter().any(|segment| matches!(*segment, "mpsc" | "flume" | "kanal" | "async_channel" | "crossbeam_channel") || segment.ends_with("channel"))
}

fn is_unbounded_channel_prefix(prefix: &[&str]) -> bool {
    is_channel_prefix(prefix) || prefix.iter().any(|segment| matches!(*segment, "tokio" | "futures" | "sync"))
}

fn is_std_mem_prefix(prefix: &[&str]) -> bool {
    prefix.contains(&"mem")
}

fn is_risky_import(entry: &RustUse) -> bool {
    let segments: Vec<&str> = entry.full_path.iter().map(String::as_str).collect();
    let Some((&last, prefix)) = segments.split_last() else {
        return false;
    };
    if last == "forget" && is_std_mem_prefix(prefix) {
        return true;
    }
    if last == "channel" && prefix.contains(&"mpsc") && !prefix.contains(&"tokio") && prefix.contains(&"std") {
        return true;
    }
    if !entry.is_renamed || entry.local_name == "_" || entry.local_name == last {
        return false;
    }
    match last {
        "unbounded_channel" => prefix.is_empty() || is_unbounded_channel_prefix(prefix),
        "unbounded" => is_channel_prefix(prefix),
        "ManuallyDrop" => prefix.is_empty() || is_std_mem_prefix(prefix),
        _ => false,
    }
}

fn has_zero_arguments(call: &ResolvedCall<'_>) -> bool {
    call.arguments.is_some_and(|args| !args.children().any(|child| child.is_named()))
}

fn has_wildcard(wildcards: &[Vec<String>], matches_prefix: impl Fn(&[&str]) -> bool) -> bool {
    wildcards.iter().any(|entry| {
        let refs: Vec<&str> = entry.iter().map(String::as_str).collect();
        matches_prefix(&refs)
    })
}

fn is_risky_call(call: &ResolvedCall<'_>, wildcards: &[Vec<String>]) -> bool {
    if matches!(call.target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
        return false;
    }
    let segments = call.target.full_segments();
    let Some((&last, prefix)) = segments.split_last() else {
        return false;
    };
    match last {
        "forget" => is_std_mem_prefix(prefix) || (prefix.is_empty() && has_wildcard(wildcards, is_std_mem_prefix)),
        "new" => prefix.last().copied() == Some("ManuallyDrop"),
        "leak" => matches!(prefix.last().copied(), Some("Box" | "Vec" | "String")),
        "channel" => {
            let is_std_mpsc = |parts: &[&str]| parts.contains(&"mpsc") && !parts.contains(&"tokio");
            let is_from_mpsc = is_std_mpsc(prefix) || (prefix.is_empty() && has_wildcard(wildcards, |parts| is_std_mpsc(parts) && parts.contains(&"std")));
            is_from_mpsc && (call.is_callback || has_zero_arguments(call))
        }
        "unbounded_channel" => prefix.is_empty() || is_unbounded_channel_prefix(prefix),
        "unbounded" => prefix.is_empty() || is_channel_prefix(prefix),
        _ => false,
    }
}

fn is_use_line(code: &str, start: usize) -> bool {
    let line_start = code[..start].rfind('\n').map_or(0, |index| index + 1);
    let prefix = code[line_start..start].trim_start();
    prefix.starts_with("use ") || (prefix.starts_with("pub") && prefix.contains("use "))
}

fn risks_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Rust);
    let targets = RustTargets::of(tree);
    let mut offsets: BTreeSet<usize> = SYNTAX_RISK.ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    offsets.extend(BARE_LEAK.ranges_in(&masked.code).into_iter().filter(|found| !is_use_line(&masked.code, found.start)).map(|found| found.end - 1));
    for entry in &targets.uses {
        if is_risky_import(entry) {
            offsets.insert(entry.offset);
        }
    }
    for call in &targets.calls {
        if is_risky_call(call, &targets.wildcard_prefixes) {
            offsets.insert(call.call_start);
        }
    }
    offsets.into_iter().collect()
}
