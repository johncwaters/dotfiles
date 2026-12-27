use crate::call_target::python::{PythonTargets, unquote_python};
use crate::call_target::{ResolvedCall, Target};
use crate::file_kind::FileKind;
use crate::language::Language::Python;
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const BLIND_EXCEPTS: Rule = Rule {
    id: "no-blind-except",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "except that catches everything or drops the error", many: "excepts that catch everything or drop the error" },
    why: "it also catches the typo and the missing file nobody thought of, and the program goes on as if nothing happened",
    instead: "name the exception this line can raise and handle it, report it, or raise it again; use contextlib.suppress for the one that is expected",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["BLE001", "E722"])), Check::Linter(Linted::second_reading_by(Linter::Ruff, &["S110"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "try:\n    cards = read_cards(path)\nexcept Exception:\n    cards = []",
        write: "try:\n    cards = read_cards(path)\nexcept FileNotFoundError:\n    cards = []",
    }],
    passing: &[Passing { languages: &[Python], code: "try:\n    send(card)\nexcept Exception:\n    close(port)\n    raise" }],
};

pub const UNCHECKED_SUBPROCESSES: Rule = Rule {
    id: "subprocess-check",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "subprocess.run with no check=", many: "subprocess.run calls with no check=" },
    why: "a command that fails looks like one that worked, and the next line reads output that is not there",
    instead: "pass check=True, or check=False where the code reads returncode itself",
    checks: &[Check::Tree { languages: &[Python], offsets: unchecked_subprocesses_in }],
    rewrites: &[Rewrite { languages: &[Python], refused: "import subprocess\n\nsubprocess.run([\"git\", \"fetch\"])", write: "import subprocess\n\nsubprocess.run([\"git\", \"fetch\"], check=True)" }],
    passing: &[
        Passing { languages: &[Python], code: "import subprocess\n\nis_clean = subprocess.run([\"git\", \"diff\", \"--quiet\"], check=False).returncode == 0" },
        Passing { languages: &[Python], code: "import subprocess\n\nsubprocess.run([\"git\", \"fetch\"], **{\"check\": True})" },
    ],
};

pub const LOST_ASYNC_WORK: Rule = Rule {
    id: "no-lost-async-work",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated],
    counted: Counted { one: "lost task or blocked event loop", many: "lost tasks or blocked event loops" },
    why: "a task nobody holds can be collected before it ends and its error is never seen, and one blocking call stops every other task",
    instead: "keep the task and await it, or start it in a TaskGroup; call the async form of whatever blocks",
    checks: &[Check::Tree { languages: &[Python], offsets: indirect_lost_async_work_in }, Check::Linter(Linted::by(Linter::Ruff, &["RUF006", "ASYNC"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    for card in cards:\n        asyncio.create_task(send(card))",
        write: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    async with asyncio.TaskGroup() as group:\n        for card in cards:\n            group.create_task(send(card))",
    }],
    passing: &[Passing { languages: &[Python], code: "import asyncio\n\nasync def send_all(cards: list[Card]) -> None:\n    await asyncio.gather(*(send(card) for card in cards))" }],
};

pub const MISSING_ANNOTATIONS: Rule = Rule {
    id: "python-annotations",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test, FileKind::Migration],
    counted: Counted { one: "missing Python type", many: "missing Python types" },
    why: "the type checker skips what has no type, so a wrong call is found when it runs",
    instead: "write the type of every parameter and of the return value, -> None included",
    checks: &[Check::Linter(Linted::by(Linter::Ruff, &["ANN"]))],
    rewrites: &[Rewrite {
        languages: &[Python],
        refused: "def price_of(card, count=1):\n    return card.price * count",
        write: "def price_of(card: Card, count: int = 1) -> int:\n    return card.price * count",
    }],
    passing: &[Passing { languages: &[Python], code: "class Deck:\n    def close(self) -> None:\n        self.port.close()" }],
};

const BLOCKING_SUBPROCESS: [&str; 5] = ["run", "call", "check_call", "check_output", "Popen"];
const BLOCKING_HTTP: [&str; 7] = ["get", "post", "put", "delete", "patch", "head", "request"];

fn is_subprocess_run(target: &Target) -> bool {
    match target {
        Target::Imported { module, path } => module == "subprocess" && path.as_slice() == ["run"],
        Target::Global(path) => path.as_slice() == ["subprocess", "run"],
        _ => false,
    }
}

fn mapping_contains_check(expression: Place<'_>, dict_keys_by_name: Option<&HashMap<String, HashSet<String>>>) -> bool {
    let mut pending = vec![expression];
    for _ in 0..16 {
        let Some(current) = pending.pop() else {
            return false;
        };
        match current.kind() {
            "parenthesized_expression" => pending.extend(current.children().find(|child| child.is_named())),
            "binary_operator" if current.operator() == Some("|") => {
                pending.extend(current.field("left"));
                pending.extend(current.field("right"));
            }
            "dictionary" => {
                let has_check = current.children().filter(|child| child.kind() == "pair").any(|pair| pair.field("key").and_then(|found| unquote_python(found.text())).as_deref() == Some("check"));
                if has_check {
                    return true;
                }
            }
            "call" if current.field("function").is_some_and(|callee| callee.text() == "dict") => {
                let has_check =
                    current.field("arguments").into_iter().flat_map(Place::children).any(|child| child.kind() == "keyword_argument" && child.field("name").is_some_and(|name| name.text() == "check"));
                if has_check {
                    return true;
                }
            }
            "identifier" if dict_keys_by_name.and_then(|map| map.get(current.text())).is_some_and(|keys| keys.contains("check")) => return true,
            _ => {}
        }
    }
    false
}

fn supplies_check(call: &ResolvedCall<'_>, dict_keys_by_name: Option<&HashMap<String, HashSet<String>>>) -> bool {
    if call.preset_keywords.iter().any(|keyword| keyword == "check") {
        return true;
    }
    let Some(arguments) = call.arguments else {
        return false;
    };
    for child in arguments.children().filter(|child| child.is_named()) {
        if child.kind() == "keyword_argument" && child.field("name").is_some_and(|name| name.text() == "check") {
            return true;
        }
        if call.is_callback
            && child.kind() == "keyword_argument"
            && child.field("name").is_some_and(|name| matches!(name.text(), "kwargs" | "kwds"))
            && child.field("value").is_some_and(|expr| mapping_contains_check(expr, dict_keys_by_name))
        {
            return true;
        }
        if child.kind() == "dictionary_splat" && child.children().find(|part| part.is_named()).is_some_and(|expr| mapping_contains_check(expr, dict_keys_by_name)) {
            return true;
        }
    }
    false
}

fn unchecked_subprocesses_in(tree: &SyntaxTree) -> Vec<usize> {
    let targets = PythonTargets::of(tree);
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        if is_subprocess_run(&call.target) && !supplies_check(call, targets.dict_keys_for(call.call.id())) {
            offsets.insert(call.call_start);
        }
    }
    offsets.into_iter().collect()
}

fn is_task_creator(target: &Target) -> bool {
    match target {
        Target::Imported { module, path } => module == "asyncio" && matches!(path.as_slice(), [name] if name == "create_task" || name == "ensure_future"),
        _ => false,
    }
}

fn is_blocking_target(target: &Target) -> bool {
    let Target::Imported { module, path } = target else {
        return false;
    };
    let name = path.last().map(String::as_str).unwrap_or_default();
    match module.as_str() {
        "time" => name == "sleep",
        "subprocess" => BLOCKING_SUBPROCESS.contains(&name),
        "requests" | "httpx" => BLOCKING_HTTP.contains(&name),
        "os" => name == "system",
        "urllib" | "urllib.request" => name == "urlopen",
        "socket" => name == "create_connection",
        _ => false,
    }
}

fn is_covered_by_ruff_async(target: &Target) -> bool {
    !matches!(target, Target::Imported { module, path } if module == "socket" && path.last().map(String::as_str) == Some("create_connection"))
}

fn is_direct_ruff_syntax(call: &ResolvedCall<'_>, static_import_calls: &HashSet<usize>) -> bool {
    if call.is_callback || !call.preset_keywords.is_empty() || !is_covered_by_ruff_async(&call.target) {
        return false;
    }
    if !static_import_calls.contains(&call.call.id()) {
        return false;
    }
    let Some(callee) = call.call.field("function") else {
        return false;
    };
    let expected = call.target.last_name().unwrap_or_default();
    match callee.kind() {
        "identifier" => callee.text() == expected,
        "attribute" => callee.field("attribute").is_some_and(|attr| attr.text() == expected) && callee.field("object").is_some_and(|receiver| receiver.kind() == "identifier"),
        _ => false,
    }
}

fn is_discarded_call(call: Place<'_>) -> bool {
    let Some(parent) = call.parent() else {
        return false;
    };
    if parent.kind() == "expression_statement" {
        return true;
    }
    parent.kind() == "argument_list"
        && parent.parent().is_some_and(|outer| {
            outer.kind() == "call"
                && outer.field("function").is_some_and(|callee| matches!(callee.text(), "list" | "tuple"))
                && outer.parent().is_some_and(|stmt| stmt.kind() == "expression_statement")
        })
}

const WORKER_OFFLOAD_NAMES: [&str; 6] = ["to_thread", "submit", "run_in_executor", "apply_async", "Thread", "Process"];
const WORKER_OFFLOAD_MODULES: [&str; 5] = ["asyncio", "anyio", "threading", "multiprocessing", "concurrent"];

fn is_anyio_run_sync_target(target: &Target) -> bool {
    let Target::Imported { module, path } = target else {
        return false;
    };
    path.last().map(String::as_str) == Some("run_sync") && (module == "anyio.to_thread" || (module == "anyio" && path.iter().any(|segment| segment == "to_thread")))
}

fn is_worker_offload_target(target: &Target) -> bool {
    if is_anyio_run_sync_target(target) {
        return true;
    }
    match target {
        Target::Imported { module, .. } => {
            let root = module.split('.').next().unwrap_or(module);
            WORKER_OFFLOAD_MODULES.contains(&root) && target.last_name().is_some_and(|name| WORKER_OFFLOAD_NAMES.contains(&name))
        }
        Target::Global(segments) => segments.len() >= 2 && segments.last().is_some_and(|name| WORKER_OFFLOAD_NAMES.contains(&name.as_str())),
        Target::LocalFunction { .. } | Target::OwnMethod { .. } => false,
    }
}

fn is_worker_offload_call(call: Place<'_>, direct_targets: &HashMap<usize, &Target>) -> bool {
    if let Some(target) = direct_targets.get(&call.id()) {
        return is_worker_offload_target(target);
    }
    let Some(callee) = call.field("function").filter(|node| node.kind() == "attribute") else {
        return false;
    };
    let name = callee.field("attribute").map(Place::text).unwrap_or_default();
    WORKER_OFFLOAD_NAMES.contains(&name) || (name == "run_sync" && callee.field("object").is_some_and(|owner| owner.text().ends_with("to_thread")))
}

fn indirect_lost_async_work_in(tree: &SyntaxTree) -> Vec<usize> {
    let targets = PythonTargets::of(tree);
    let direct_targets: HashMap<usize, &Target> = targets.calls.iter().filter(|call| !call.is_callback).map(|call| (call.call.id(), &call.target)).collect();
    let mut offsets = BTreeSet::new();
    for call in &targets.calls {
        if is_direct_ruff_syntax(call, &targets.static_import_calls) {
            continue;
        }
        if is_task_creator(&call.target) && is_discarded_call(call.call) {
            offsets.insert(call.call_start);
            continue;
        }
        if call.is_callback && is_worker_offload_call(call.call, &direct_targets) {
            continue;
        }
        if is_blocking_target(&call.target) && targets.is_in_async(call.call_start) {
            offsets.insert(call.call_start);
        }
    }
    offsets.into_iter().collect()
}
