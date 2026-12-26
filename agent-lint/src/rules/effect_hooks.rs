use crate::call_target::Target;
use crate::call_target::script::ScriptTargets;
use crate::file_kind::FileKind;
use crate::language::Language::{Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashSet};

pub const EFFECT_HOOKS: Rule = Rule {
    id: "no-effect-hooks",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "effect hook call", many: "effect hook calls" },
    why: "an effect runs after the paint and again whenever a dependency changes, so the screen shows a stale value first and the cause of the work is hidden",
    instead: "compute derived values during render, run side effects in the event handler that causes them, fetch through the app's data layer or loader, subscribe to external stores with useSyncExternalStore, and reset state with a key",
    checks: &[Check::Tree { languages: &[TypeScript, Tsx], offsets: effect_hooks_in }],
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
        Passing { languages: &[TypeScript, Tsx], code: "class Panel {\n    useEffect() {}\n    mount() {\n        this.useEffect();\n    }\n}" },
    ],
};

static EFFECT_HOOK: Pattern = Pattern::new(r"^use(?:Isomorphic)?(?:Layout|Insertion)?Effect$");

fn is_effect_hook_target(target: &Target) -> bool {
    if matches!(target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
        return false;
    }
    target.last_name().is_some_and(|name| EFFECT_HOOK.matches(name))
}

fn unwrap_callee(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..8 {
        let is_wrap = matches!(current.kind(), "parenthesized_expression" | "as_expression" | "satisfies_expression" | "non_null_expression" | "type_assertion");
        let Some(inner) = is_wrap.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

fn direct_effect_callee_matches(call: Place<'_>) -> bool {
    let Some(callee) = call.field("function").map(unwrap_callee) else {
        return false;
    };
    match callee.kind() {
        "identifier" => EFFECT_HOOK.matches(callee.text()),
        "member_expression" => callee.field("property").is_some_and(|prop| EFFECT_HOOK.matches(prop.text())),
        _ => false,
    }
}

fn effect_hooks_in(tree: &SyntaxTree) -> Vec<usize> {
    let targets = ScriptTargets::of(tree);
    let mut offsets = BTreeSet::new();
    let mut allowed_calls = HashSet::new();
    for call in &targets.calls {
        if !call.is_callback && matches!(call.target, Target::OwnMethod { .. } | Target::LocalFunction { .. }) {
            allowed_calls.insert(call.call.id());
        }
        if is_effect_hook_target(&call.target) {
            offsets.insert(call.call_start);
        }
    }
    for place in tree.places().filter(|place| place.kind() == "call_expression") {
        if !allowed_calls.contains(&place.id()) && direct_effect_callee_matches(place) {
            offsets.insert(place.start());
        }
    }
    for alias in &targets.aliases {
        let is_renamed = alias.target.last_name().is_some_and(|original| original != alias.local_name);
        if is_effect_hook_target(&alias.target) && (is_renamed || alias.is_type_cast) {
            offsets.insert(alias.offset);
        }
    }
    for exported in &targets.exports {
        if exported.alias.is_some() && is_effect_hook_target(&exported.target) {
            offsets.insert(exported.offset);
        }
    }
    for place in tree.places().filter(|place| place.kind() == "function_declaration") {
        if place.field("name").is_some_and(|name| EFFECT_HOOK.matches(name.text())) {
            offsets.insert(place.start());
        }
    }
    offsets.into_iter().collect()
}
