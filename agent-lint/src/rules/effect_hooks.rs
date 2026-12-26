use crate::call_target::Target;
use crate::call_target::script::ScriptTargets;
use crate::file_kind::FileKind;
use crate::language::Language::{Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::SyntaxTree;
use std::collections::BTreeSet;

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
const REACT_GLOBAL_OWNERS: [&str; 3] = ["React", "Preact", "ReactDOM"];
const REACT_EFFECT_PACKAGES: [&str; 6] = ["hono/jsx", "fre", "inferno", "inferno-compat", "usehooks-ts", "use-isomorphic-layout-effect"];

fn is_react_effect_module(module: &str) -> bool {
    if module.starts_with('.') || module.starts_with('/') {
        return false;
    }
    let lowered = module.trim_start_matches("npm:").trim_start_matches("jsr:").to_ascii_lowercase();
    if lowered.contains("react") || lowered.contains("preact") {
        return true;
    }
    REACT_EFFECT_PACKAGES.iter().any(|pkg| lowered == *pkg || lowered.starts_with(&format!("{pkg}/")))
}

fn is_effect_hook_target(target: &Target) -> bool {
    match target {
        Target::OwnMethod { .. } | Target::LocalFunction { .. } => false,
        Target::Imported { module, path } => is_react_effect_module(module) && path.last().is_some_and(|name| EFFECT_HOOK.matches(name)),
        Target::Global(path) => match path.as_slice() {
            [name] => EFFECT_HOOK.matches(name),
            [owner, name] if REACT_GLOBAL_OWNERS.contains(&owner.as_str()) => EFFECT_HOOK.matches(name),
            _ => false,
        },
    }
}

fn effect_hooks_in(tree: &SyntaxTree) -> Vec<usize> {
    let targets = ScriptTargets::of(tree);
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        if is_effect_hook_target(&call.target) {
            offsets.insert(call.call_start);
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
