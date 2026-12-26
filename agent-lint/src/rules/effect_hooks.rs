use crate::file_kind::FileKind;
use crate::language::Language::{Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::Place;

pub const EFFECT_HOOKS: Rule = Rule {
    id: "no-effect-hooks",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "effect hook call", many: "effect hook calls" },
    why: "an effect runs after the paint and again whenever a dependency changes, so the screen shows a stale value first and the cause of the work is hidden",
    instead: "compute derived values during render, run side effects in the event handler that causes them, fetch through the app's data layer or loader, subscribe to external stores with useSyncExternalStore, and reset state with a key",
    checks: &[Check::Nodes {
        languages: &[TypeScript, Tsx],
        node_kinds: &["call_expression", "import_specifier", "export_specifier", "as_expression", "function_declaration", "variable_declarator", "pair_pattern"],
        counts: names_an_effect_hook,
    }],
    rewrites: &[
        Rewrite { languages: &[TypeScript, Tsx], refused: "const [total, setTotal] = useState(0);\nuseEffect(() => { setTotal(sumOf(rows)); }, [rows]);", write: "const total = sumOf(rows);" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "export { useEffect as useMount } from 'react';", write: "export { useSyncExternalStore } from 'react';" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "import { useEffect as useMount } from 'react';", write: "import { useSyncExternalStore } from 'react';" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "const { useEffect: useMount } = React;", write: "const { useMemo } = React;" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "const useMount = React.useEffect;", write: "const useTotal = React.useMemo;" },
        Rewrite { languages: &[TypeScript, Tsx], refused: "const useMount = React.useEffect as Runner;", write: "const useTotal = React.useMemo as Runner;" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "import { useEffect } from 'react';" },
        Passing { languages: &[TypeScript, Tsx], code: "export const bannedHook = 'useEffect';" },
        Passing { languages: &[TypeScript, Tsx], code: "const isOnline = useSyncExternalStore(subscribe, readIsOnline);" },
    ],
};

static EFFECT_HOOK: Pattern = Pattern::new(r"^use(?:Isomorphic)?(?:Layout|Insertion)?Effect$");
const CALL_METHODS: [&str; 3] = ["call", "apply", "bind"];

fn unwrap_wrapper(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    loop {
        if current.kind() == "parenthesized_expression" {
            let Some(inner) = current.children().find(|child| child.is_named() && child.kind() != "comment") else {
                break;
            };
            current = inner;
            continue;
        }
        if matches!(current.kind(), "satisfies_expression" | "as_expression") {
            let Some(inner) = current.first_child() else {
                break;
            };
            current = inner;
            continue;
        }
        break;
    }
    current
}

fn target_name_in(expression: Place<'_>) -> Option<(Place<'_>, bool)> {
    let mut current = unwrap_wrapper(expression);
    loop {
        if current.kind() == "member_expression"
            && let Some(property) = current.field("property")
        {
            if CALL_METHODS.contains(&property.text())
                && let Some(object) = current.field("object")
            {
                current = unwrap_wrapper(object);
                continue;
            }
            return Some((property, false));
        }
        if current.kind() == "subscript_expression" {
            return current.field("index").map(|index| (unwrap_wrapper(index), true));
        }
        return Some((current, false));
    }
}

fn named_place(place: Place<'_>) -> Option<(Place<'_>, bool)> {
    match place.kind() {
        "call_expression" => place.field("function").and_then(target_name_in),
        "import_specifier" | "export_specifier" => place.field("name").filter(|_| place.field("alias").is_some()).map(|name| (name, true)),
        "function_declaration" => place.field("name").map(|name| (name, false)),
        "variable_declarator" => place.field("value").and_then(target_name_in),
        "pair_pattern" => {
            let key = place.field("key")?;
            if key.kind() == "computed_property_name" {
                return key.children().find(|child| child.is_named() && child.kind() != "comment").map(|inner| (unwrap_wrapper(inner), true));
            }
            Some((key, true))
        }
        _ => place.first_child().and_then(target_name_in),
    }
}

fn hex_escape(rest: &str) -> Option<(char, usize)> {
    if let Some(hex) = rest.strip_prefix('x').and_then(|tail| tail.get(..2)) {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|letter| (letter, 3));
    }
    if let Some(braced) = rest.strip_prefix("u{")
        && let Some(end) = braced.find('}')
    {
        return u32::from_str_radix(&braced[..end], 16).ok().and_then(char::from_u32).map(|letter| (letter, end + 3));
    }
    if let Some(hex) = rest.strip_prefix('u').and_then(|tail| tail.get(..4)) {
        return u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|letter| (letter, 5));
    }
    None
}

fn decode_js_escapes(raw: &str) -> String {
    let mut decoded = String::with_capacity(raw.len());
    let mut index = 0;
    let bytes = raw.as_bytes();
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && let Some((letter, width)) = hex_escape(&raw[index + 1..])
        {
            decoded.push(letter);
            index += 1 + width;
            continue;
        }
        let Some(letter) = raw[index..].chars().next() else {
            break;
        };
        decoded.push(letter);
        index += letter.len_utf8();
    }
    decoded
}

fn names_an_effect_hook(place: Place) -> bool {
    named_place(place).is_some_and(|(name, is_key)| {
        if !is_key {
            return EFFECT_HOOK.matches(name.text());
        }
        let trimmed = name.text().trim_matches(['"', '\'', '`']);
        if trimmed.contains('\\') {
            return EFFECT_HOOK.matches(&decode_js_escapes(trimmed));
        }
        EFFECT_HOOK.matches(trimmed)
    })
}
