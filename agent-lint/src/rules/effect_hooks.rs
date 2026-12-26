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
        Passing { languages: &[TypeScript, Tsx], code: "const isOnline = useSyncExternalStore(subscribe, readIsOnline);" },
    ],
};

static EFFECT_HOOK: Pattern = Pattern::new(r"^use(?:Isomorphic)?(?:Layout|Insertion)?Effect$");

fn last_name_in(expression: Place<'_>) -> Place<'_> {
    expression.field("property").unwrap_or(expression)
}

fn named_place(place: Place<'_>) -> Option<Place<'_>> {
    match place.kind() {
        "call_expression" => place.field("function").map(last_name_in),
        "import_specifier" | "export_specifier" => place.field("name").filter(|_| place.field("alias").is_some()),
        "function_declaration" => place.field("name"),
        "variable_declarator" => place.field("value").map(last_name_in),
        "pair_pattern" => place.field("key"),
        _ => place.first_child().map(last_name_in),
    }
}

fn names_an_effect_hook(place: Place) -> bool {
    named_place(place).is_some_and(|name| EFFECT_HOOK.matches(name.text()))
}
