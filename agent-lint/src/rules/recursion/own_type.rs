#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OwnKind {
    Direct,
    Optional,
    Collection,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TypeDialect {
    Script,
    Rust,
    Go,
}

const MAX_UNWRAP_STEPS: usize = 64;
const RUST_DIRECT_WRAPPERS: [&str; 12] = ["Box", "Arc", "Rc", "RefCell", "Cell", "Mutex", "RwLock", "Weak", "Pin", "NonNull", "Cow", "ManuallyDrop"];
const RUST_OPTIONAL_WRAPPERS: [&str; 2] = ["Option", "Result"];
const RUST_COLLECTIONS: [&str; 5] = ["Vec", "VecDeque", "LinkedList", "HashSet", "BTreeSet"];
const RUST_MAP_VALUES: [&str; 2] = ["HashMap", "BTreeMap"];
const SCRIPT_DIRECT_WRAPPERS: [&str; 4] = ["Readonly", "NonNullable", "Partial", "Required"];
const SCRIPT_COLLECTIONS: [&str; 8] = ["Array", "ReadonlyArray", "Set", "ReadonlySet", "Iterable", "IterableIterator", "Iterator", "AsyncIterable"];
const SCRIPT_MAP_VALUES: [&str; 4] = ["Record", "Map", "ReadonlyMap", "WeakMap"];
const NULLISH_TYPES: [&str; 4] = ["null", "undefined", "void", "never"];

fn combine_kind(outer: OwnKind, inner: OwnKind) -> OwnKind {
    match (outer, inner) {
        (OwnKind::Collection, _) | (_, OwnKind::Collection) => OwnKind::Collection,
        (OwnKind::Optional, _) | (_, OwnKind::Optional) => OwnKind::Optional,
        (OwnKind::Direct, OwnKind::Direct) => OwnKind::Direct,
    }
}

fn find_matching_close(text: &str, open: u8, close: u8) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0_usize;
    let mut index = 0;
    while index < bytes.len() {
        if close == b'>' && bytes[index] == b'-' && bytes.get(index + 1) == Some(&b'>') {
            index += 2;
            continue;
        }
        if bytes[index] == open {
            depth += 1;
        }
        if bytes[index] == close {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(index);
            }
        }
        index += 1;
    }
    None
}

fn split_top_level(text: &str, separator: u8) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'-' && bytes.get(index + 1) == Some(&b'>') {
            index += 2;
            continue;
        }
        match bytes[index] {
            b'<' | b'(' | b'[' | b'{' => depth += 1,
            b'>' | b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            found if found == separator && depth == 0 => {
                parts.push(text[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    parts.push(text[start..].trim());
    parts
}

fn strip_rust_ref_prefix(text: &str) -> Option<&str> {
    let after_amp = text.strip_prefix('&')?.trim_start();
    let after_lifetime = after_amp.strip_prefix('\'').map_or(after_amp, |rest| {
        let end = rest.find(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').unwrap_or(rest.len());
        rest[end..].trim_start()
    });
    Some(after_lifetime.strip_prefix("mut ").map_or(after_lifetime, str::trim_start))
}

fn strip_go_array_prefix(text: &str) -> Option<&str> {
    if !text.starts_with('[') {
        return None;
    }
    let close = find_matching_close(text, b'[', b']')?;
    let after = text[close + 1..].trim_start();
    (!after.is_empty()).then_some(after)
}

fn strip_enclosing_parens(text: &str) -> Option<&str> {
    if !text.starts_with('(') {
        return None;
    }
    let close = find_matching_close(text, b'(', b')')?;
    (close + 1 == text.len()).then(|| text[1..close].trim())
}

fn strip_rust_slice(text: &str) -> Option<&str> {
    if !text.starts_with('[') {
        return None;
    }
    let close = find_matching_close(text, b'[', b']')?;
    if close + 1 != text.len() {
        return None;
    }
    let inner = text[1..close].trim();
    split_top_level(inner, b';').into_iter().next().filter(|part| !part.is_empty())
}

fn strip_word_prefix<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(word)?;
    rest.chars().next()?.is_ascii_whitespace().then(|| rest.trim_start())
}

fn split_generic(text: &str, open: u8, close: u8) -> Option<(&str, &str)> {
    let start = text.bytes().position(|byte| byte == open)?;
    let relative_close = find_matching_close(&text[start..], open, close)?;
    if start + relative_close + 1 != text.len() {
        return None;
    }
    let base = text[..start].trim().trim_end_matches("::");
    let args = text[start + 1..start + relative_close].trim();
    (!base.is_empty()).then_some((base, args))
}

fn rust_std_container_name(base: &str) -> Option<&str> {
    if !base.contains("::") {
        return Some(base);
    }
    let trimmed = base.strip_prefix("::").unwrap_or(base);
    let is_std = trimmed.starts_with("std::") || trimmed.starts_with("core::") || trimmed.starts_with("alloc::");
    is_std.then(|| trimmed.rsplit("::").next()).flatten()
}

fn strip_go_map_value(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("map")?;
    let bracketed = rest.trim_start();
    if !bracketed.starts_with('[') {
        return None;
    }
    let close = find_matching_close(bracketed, b'[', b']')?;
    let value = bracketed[close + 1..].trim_start();
    (!value.is_empty()).then_some(value)
}

fn nth_non_lifetime_arg(args: &str, position: usize) -> Option<&str> {
    split_top_level(args, b',').into_iter().filter(|part| !part.is_empty() && !part.starts_with('\'')).nth(position)
}

fn unwrap_generic<'a>(text: &'a str, class_name: &str, dialect: TypeDialect) -> Option<(OwnKind, Option<&'a str>)> {
    let (open, close) = if dialect == TypeDialect::Go { (b'[', b']') } else { (b'<', b'>') };
    let (base, args) = split_generic(text, open, close)?;
    if base == class_name || (dialect == TypeDialect::Rust && base == "Self") {
        return Some((OwnKind::Direct, None));
    }
    match dialect {
        TypeDialect::Script => {
            if SCRIPT_DIRECT_WRAPPERS.contains(&base) {
                return Some((OwnKind::Direct, nth_non_lifetime_arg(args, 0)));
            }
            if SCRIPT_MAP_VALUES.contains(&base) {
                return Some((OwnKind::Collection, nth_non_lifetime_arg(args, 1)));
            }
            SCRIPT_COLLECTIONS.contains(&base).then(|| (OwnKind::Collection, nth_non_lifetime_arg(args, 0)))
        }
        TypeDialect::Rust => {
            let short = rust_std_container_name(base)?;
            if RUST_DIRECT_WRAPPERS.contains(&short) {
                return Some((OwnKind::Direct, nth_non_lifetime_arg(args, 0)));
            }
            if RUST_OPTIONAL_WRAPPERS.contains(&short) {
                return Some((OwnKind::Optional, nth_non_lifetime_arg(args, 0)));
            }
            if RUST_MAP_VALUES.contains(&short) {
                return Some((OwnKind::Collection, nth_non_lifetime_arg(args, 1)));
            }
            RUST_COLLECTIONS.contains(&short).then(|| (OwnKind::Collection, nth_non_lifetime_arg(args, 0)))
        }
        TypeDialect::Go => None,
    }
}

fn unwrap_prefix_or_suffix(text: &str, dialect: TypeDialect) -> Option<(OwnKind, &str)> {
    if let Some(inner) = strip_enclosing_parens(text) {
        return Some((OwnKind::Direct, inner));
    }
    match dialect {
        TypeDialect::Script => {
            if let Some(inner) = strip_word_prefix(text, "readonly") {
                return Some((OwnKind::Direct, inner));
            }
            if let Some(inner) = text.strip_suffix("[]") {
                return Some((OwnKind::Collection, inner.trim_end()));
            }
            text.strip_suffix('?').map(|inner| (OwnKind::Direct, inner.trim_end()))
        }
        TypeDialect::Rust => {
            if let Some(inner) = strip_rust_ref_prefix(text) {
                return Some((OwnKind::Direct, inner));
            }
            if let Some(inner) = strip_word_prefix(text, "mut") {
                return Some((OwnKind::Direct, inner));
            }
            if let Some(inner) = text.strip_prefix("*const ").or_else(|| text.strip_prefix("*mut ")) {
                return Some((OwnKind::Direct, inner.trim_start()));
            }
            strip_rust_slice(text).map(|inner| (OwnKind::Collection, inner))
        }
        TypeDialect::Go => {
            if let Some(inner) = text.strip_prefix("...") {
                return Some((OwnKind::Collection, inner.trim_start()));
            }
            if let Some(inner) = strip_go_map_value(text) {
                return Some((OwnKind::Collection, inner));
            }
            if let Some(inner) = strip_go_array_prefix(text) {
                return Some((OwnKind::Collection, inner));
            }
            text.strip_prefix('*').map(|inner| (OwnKind::Direct, inner.trim_start()))
        }
    }
}

enum Step<'a> {
    Branches(Vec<&'a str>),
    Unwrap(OwnKind, &'a str),
    Matched(OwnKind),
    Reject,
}

fn next_step<'a>(text: &'a str, class_name: &str, dialect: TypeDialect) -> Step<'a> {
    if text.is_empty() {
        return Step::Reject;
    }
    if dialect == TypeDialect::Script {
        let union_parts = split_top_level(text, b'|');
        if union_parts.len() > 1 {
            let branches: Vec<&str> = union_parts.into_iter().filter(|part| !NULLISH_TYPES.contains(part)).collect();
            return if branches.is_empty() { Step::Reject } else { Step::Branches(branches) };
        }
    }
    if let Some((layer, inner)) = unwrap_prefix_or_suffix(text, dialect) {
        return Step::Unwrap(layer, inner);
    }
    if text == class_name || (dialect == TypeDialect::Rust && text == "Self") || (dialect == TypeDialect::Script && text == "this") {
        return Step::Matched(OwnKind::Direct);
    }
    match unwrap_generic(text, class_name, dialect) {
        Some((layer, Some(inner))) => Step::Unwrap(layer, inner),
        Some((layer, None)) => Step::Matched(layer),
        None => Step::Reject,
    }
}

pub fn own_type_kind(type_text: &str, class_name: &str, dialect: TypeDialect) -> Option<OwnKind> {
    let initial = type_text.trim().strip_prefix(':').unwrap_or(type_text).trim();
    if class_name.is_empty() || initial.is_empty() {
        return None;
    }
    let mut pending = vec![(initial, OwnKind::Direct)];
    let mut resolved: Option<OwnKind> = None;
    for _ in 0..MAX_UNWRAP_STEPS {
        let Some((current, carried)) = pending.pop() else {
            return resolved;
        };
        match next_step(current.trim(), class_name, dialect) {
            Step::Branches(branches) => pending.extend(branches.into_iter().map(|branch| (branch, carried))),
            Step::Unwrap(layer, inner) => pending.push((inner, combine_kind(carried, layer))),
            Step::Matched(layer) => {
                let kind = combine_kind(carried, layer);
                resolved = Some(resolved.map_or(kind, |existing| combine_kind(existing, kind)));
            }
            Step::Reject => continue,
        }
    }
    resolved
}
