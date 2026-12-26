use crate::call_target::rust::{RustTargets, RustUse};
use crate::call_target::{ResolvedCall, Target};
use crate::file_kind::FileKind;
use crate::language::Language::Rust;
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};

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

static SYNTAX_RISK: Pattern = Pattern::new(r"\bunsafe(?:\s*\{|\s+(?:fn|impl|trait|extern)\b)|\bmacro_rules!");
static BARE_LEAK: Pattern = Pattern::new(r"\b(?:mem::forget|ManuallyDrop(?:::<[^>]{0,200}>)?::new|(?:Box|Vec|String)(?:::<[^>]{0,200}>)?::leak)(?:::<[^>]{0,200}>)?\b(?!\s*\()");
const STD_LEAK_TYPES: [&str; 6] = ["Vec", "String", "Box", "CString", "OsString", "PathBuf"];
const STD_LEAK_METHODS: [&str; 6] = ["to_string", "to_owned", "into_boxed_slice", "into_boxed_str", "into_string", "into_vec"];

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum LeakClass {
    Std,
    Local,
    Unknown,
}

fn strip_rust_type_base(type_text: &str) -> &str {
    let stripped = type_text.trim().trim_start_matches('&').trim_start();
    let without_lifetime = stripped.strip_prefix('\'').map_or(stripped, |rest| rest.split_once(char::is_whitespace).map_or(rest, |(_, tail)| tail.trim_start()));
    let without_mut = without_lifetime.strip_prefix("mut ").map_or(without_lifetime, str::trim_start);
    without_mut.split('<').next().unwrap_or(without_mut).trim()
}

fn classify_rust_type(type_text: &str, local_types: &HashSet<&str>, type_aliases: &HashMap<&str, &str>) -> LeakClass {
    let mut current = strip_rust_type_base(type_text);
    for _ in 0..4 {
        let last = current.rsplit("::").next().unwrap_or(current);
        if STD_LEAK_TYPES.contains(&last) {
            return LeakClass::Std;
        }
        if let Some(&aliased) = type_aliases.get(current) {
            current = strip_rust_type_base(aliased);
            continue;
        }
        let is_local_path = !current.contains("::") || current.starts_with("crate::") || current.starts_with("self::") || current.starts_with("super::");
        if is_local_path && local_types.contains(last) {
            return LeakClass::Local;
        }
        break;
    }
    LeakClass::Unknown
}

fn is_std_leak_expr(expr: Place<'_>) -> bool {
    let mut current = expr;
    for _ in 0..8 {
        if matches!(current.kind(), "parenthesized_expression" | "reference_expression")
            && let Some(inner) = current.children().find(|child| child.is_named())
        {
            current = inner;
            continue;
        }
        break;
    }
    match current.kind() {
        "macro_invocation" => current.field("macro").is_some_and(|name| name.text() == "vec" || name.text() == "format"),
        "call_expression" => {
            let Some(callee) = current.field("function") else {
                return false;
            };
            if callee.kind() == "field_expression" {
                return callee.field("field").is_some_and(|method| STD_LEAK_METHODS.contains(&method.text()));
            }
            let text = callee.text();
            STD_LEAK_TYPES.iter().any(|kind| text.starts_with(&format!("{kind}::")) || text.contains(&format!("::{kind}::")))
        }
        _ => false,
    }
}

struct RustLeakSummary<'tree> {
    has_local_leak: bool,
    local_types: HashSet<&'tree str>,
    type_aliases: HashMap<&'tree str, &'tree str>,
}

fn collect_leak_summary<'tree>(tree: &'tree SyntaxTree<'tree>) -> RustLeakSummary<'tree> {
    let mut summary = RustLeakSummary { has_local_leak: false, local_types: HashSet::new(), type_aliases: HashMap::new() };
    for place in tree.places() {
        if matches!(place.kind(), "struct_item" | "enum_item" | "union_item" | "trait_item")
            && let Some(name) = place.field("name")
        {
            summary.local_types.insert(name.text());
        }
        if place.kind() == "type_item"
            && let (Some(name), Some(target)) = (place.field("name"), place.field("type"))
        {
            summary.type_aliases.insert(name.text(), target.text());
        }
        if place.kind() == "function_item"
            && place.field("name").is_some_and(|name| name.text() == "leak")
            && place.parent().and_then(Place::parent).is_some_and(|owner| matches!(owner.kind(), "impl_item" | "trait_item"))
        {
            summary.has_local_leak = true;
        }
    }
    summary
}

fn leak_call_receiver<'tree>(call: Place<'tree>) -> Option<Place<'tree>> {
    let raw_callee = call.field("function")?;
    let callee = if raw_callee.kind() == "generic_function" { raw_callee.field("function")? } else { raw_callee };
    if callee.kind() != "field_expression" || !callee.field("field").is_some_and(|field| field.text() == "leak") {
        return None;
    }
    if call.field("arguments").is_none_or(|args| args.children().any(|child| child.is_named())) {
        return None;
    }
    let mut receiver = callee.field("value")?;
    while matches!(receiver.kind(), "parenthesized_expression" | "reference_expression")
        && let Some(inner) = receiver.children().find(|child| child.is_named())
    {
        receiver = inner;
    }
    Some(receiver)
}

fn record_scoped_leak_binding<'tree>(place: Place<'tree>, summary: &RustLeakSummary<'tree>, scopes: &mut [(usize, Vec<&'tree str>)], bindings: &mut HashMap<&'tree str, Vec<LeakClass>>) {
    let binding = match place.kind() {
        "parameter" => {
            let (Some(pattern), Some(declared)) = (place.field("pattern"), place.field("type")) else {
                return;
            };
            let name = pattern.children().find(|child| child.kind() == "identifier").unwrap_or(pattern);
            (name.kind() == "identifier").then(|| (name.text(), classify_rust_type(declared.text(), &summary.local_types, &summary.type_aliases)))
        }
        "let_declaration" => {
            let Some(name) = place.field("pattern").filter(|node| node.kind() == "identifier") else {
                return;
            };
            let class = place
                .field("type")
                .map(|declared| classify_rust_type(declared.text(), &summary.local_types, &summary.type_aliases))
                .or_else(|| place.field("value").is_some_and(is_std_leak_expr).then_some(LeakClass::Std))
                .unwrap_or(LeakClass::Unknown);
            Some((name.text(), class))
        }
        _ => None,
    };
    if let Some((name, class)) = binding {
        bindings.entry(name).or_default().push(class);
        if let Some((_, names)) = scopes.last_mut() {
            names.push(name);
        }
    }
}

fn method_leak_offsets(tree: &SyntaxTree) -> Vec<usize> {
    let summary = collect_leak_summary(tree);
    let mut scopes: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut bindings: HashMap<&str, Vec<LeakClass>> = HashMap::new();
    let mut std_owner_scopes: Vec<(usize, bool)> = Vec::new();
    let mut offsets = Vec::new();
    for place in tree.places() {
        while let Some((_, ended_names)) = scopes.pop_if(|(end, _)| *end <= place.start()) {
            ended_names.into_iter().for_each(|name| {
                let _ = bindings.get_mut(name).and_then(Vec::pop);
            });
        }
        while std_owner_scopes.pop_if(|(end, _)| *end <= place.start()).is_some() {}
        if matches!(place.kind(), "source_file" | "function_item" | "closure_expression" | "block") {
            scopes.push((place.range().end, Vec::new()));
        }
        if place.kind() == "impl_item" {
            let is_std = place.field("type").is_some_and(|target| classify_rust_type(target.text(), &summary.local_types, &summary.type_aliases) == LeakClass::Std);
            std_owner_scopes.push((place.range().end, is_std));
        }
        record_scoped_leak_binding(place, &summary, &mut scopes, &mut bindings);
        let Some(receiver) = (place.kind() == "call_expression").then(|| leak_call_receiver(place)).flatten() else {
            continue;
        };
        if receiver.kind() == "self" {
            if std_owner_scopes.last().is_some_and(|(_, is_std)| *is_std) {
                offsets.push(place.range().end - 1);
            }
            continue;
        }
        let class = if receiver.kind() == "identifier" { bindings.get(receiver.text()).and_then(|stack| stack.last()).copied().unwrap_or(LeakClass::Unknown) } else { LeakClass::Unknown };
        if is_std_leak_expr(receiver) || class == LeakClass::Std || (class != LeakClass::Local && !summary.has_local_leak) {
            offsets.push(place.range().end - 1);
        }
    }
    offsets
}

fn risks_in(tree: &SyntaxTree) -> Vec<usize> {
    let masked = tree.masked_text(Rust);
    let targets = RustTargets::of(tree);
    let mut offsets: BTreeSet<usize> = SYNTAX_RISK.ranges_in(&masked.code).into_iter().map(|found| found.end - 1).collect();
    offsets.extend(BARE_LEAK.ranges_in(&masked.code).into_iter().filter(|found| !is_use_line(&masked.code, found.start)).map(|found| found.end - 1));
    offsets.extend(method_leak_offsets(tree));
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
