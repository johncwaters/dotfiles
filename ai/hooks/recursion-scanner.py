import ast
import builtins
import json
import sys
from typing import NamedTuple

FUNCTION_TYPES = (ast.FunctionDef, ast.AsyncFunctionDef)
RECEIVER_NAMES = {"self", "cls"}
ITERATING_CALL_NAMES = {"map", "filter"}
MAX_FUNCTIONS_PER_FILE = 2000
NAMED_TYPES = (*FUNCTION_TYPES, ast.ClassDef, ast.ExceptHandler)
COMPREHENSION_TYPES = (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
CAPTURE_TYPES = (ast.MatchAs, ast.MatchStar)
CONVENTIONAL_NAMES = {"_", *RECEIVER_NAMES}
BODY_OWNER_TYPES = (*FUNCTION_TYPES, ast.For, ast.AsyncFor, ast.While)
FEWEST_WRAPPED_STATEMENTS = 3
TRY_TYPES = (ast.Try, ast.TryStar) if sys.version_info >= (3, 11) else (ast.Try,)
EXIT_TYPES = (ast.Return, ast.Raise, ast.Break)
CHANGING_CONDITION_TYPES = (ast.Call, ast.Attribute, ast.Subscript, ast.Await, ast.NamedExpr)
CHANGE_TYPES = (ast.Assign, ast.AnnAssign, ast.AugAssign, ast.NamedExpr)
EXIT_CALLS = {"sys.exit", "exit", "quit", "os._exit"}
RISKY_BUILTINS = {"__import__", "eval", "exec", "input", "next", "open"}

Function = ast.FunctionDef | ast.AsyncFunctionDef
Scope = ast.Module | Function | ast.Lambda | ast.ListComp | ast.SetComp | ast.DictComp | ast.GeneratorExp
LexicalNames = dict[tuple[int, str], Function | None]
MemberNames = dict[tuple[int, str], Function]
Call = tuple[Function, Function, int]
Change = ast.Assign | ast.AnnAssign | ast.AugAssign | ast.NamedExpr


class Binding(NamedTuple):
    scopes: tuple["Scope", ...]
    name: str
    line: int
    is_parameter: bool


class Attempt(NamedTuple):
    condition_names: set[str]
    awaited_names: set[str]
    stepped_names: set[str]
    first_risk: tuple[int, int]
    advancing: ast.stmt | None
    guarded_by: dict[int, list[ast.If]]


class Placement(NamedTuple):
    node: ast.AST
    function: Function | None
    scopes: tuple[Scope, ...]
    class_body: ast.ClassDef | None
    receiver_class: ast.ClassDef | None


def enclosing_function_scopes(scopes: tuple[Scope, ...]) -> tuple[Scope, ...]:
    depth = next(index for index, scope in enumerate(scopes) if not isinstance(scope, COMPREHENSION_TYPES))
    return scopes[depth:]


def placement_inside(parent: Placement) -> Placement:
    node = parent.node
    if isinstance(node, ast.ClassDef):
        return parent._replace(class_body=node)
    if isinstance(node, FUNCTION_TYPES):
        return Placement(node, node, (node, *parent.scopes), None, parent.class_body or parent.receiver_class)
    if isinstance(node, (ast.Lambda, *COMPREHENSION_TYPES)):
        return parent._replace(scopes=(node, *parent.scopes), class_body=None)
    if isinstance(node, ast.NamedExpr):
        return parent._replace(scopes=enclosing_function_scopes(parent.scopes))
    return parent


def placements_in(tree: ast.Module) -> list[Placement]:
    placements = []
    pending = [Placement(tree, None, (tree,), None, None)]
    while pending:
        current = pending.pop()
        placements.append(current)
        inside = placement_inside(current)
        pending.extend(inside._replace(node=child) for child in ast.iter_child_nodes(current.node))
    return placements


def parameter_names(scope: Scope) -> set[str]:
    if not isinstance(scope, (*FUNCTION_TYPES, ast.Lambda)):
        return set()
    arguments = scope.args
    listed = [*arguments.posonlyargs, *arguments.args, *arguments.kwonlyargs, arguments.vararg, arguments.kwarg]
    return {argument.arg for argument in listed if argument is not None}


def bound_name_of(node: ast.AST) -> str | None:
    if isinstance(node, ast.alias):
        return node.asname or node.name.split(".")[0]
    return node.id if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store) else None


def declared_names(placements: list[Placement]) -> tuple[LexicalNames, MemberNames]:
    lexical: LexicalNames = {}
    members: MemberNames = {}
    for placement in placements:
        node = placement.node
        if isinstance(node, FUNCTION_TYPES) and placement.class_body is not None:
            members[(id(placement.class_body), node.name)] = node
            continue
        if isinstance(node, FUNCTION_TYPES):
            lexical[(id(placement.scopes[0]), node.name)] = node
            continue
        bound_name = bound_name_of(node)
        if bound_name is not None and placement.class_body is None:
            lexical.setdefault((id(placement.scopes[0]), bound_name), None)
    return lexical, members


def lexical_target(name: str, scopes: tuple[Scope, ...], lexical: LexicalNames) -> Function | None:
    for scope in scopes:
        if name in parameter_names(scope):
            return None
        if (id(scope), name) in lexical:
            return lexical[(id(scope), name)]
    return None


def target_of(callee: ast.expr, placement: Placement, lexical: LexicalNames, members: MemberNames) -> Function | None:
    if isinstance(callee, ast.Name):
        return lexical_target(callee.id, placement.scopes, lexical)
    if not isinstance(callee, ast.Attribute) or not isinstance(callee.value, ast.Name):
        return None
    if placement.receiver_class is None or callee.value.id not in {*RECEIVER_NAMES, placement.receiver_class.name}:
        return None
    return members.get((id(placement.receiver_class), callee.attr))


def reachable_from(start: Function, targets_by_caller: dict[int, list[Function]]) -> set[int]:
    reached: set[int] = set()
    pending = list(targets_by_caller.get(id(start), []))
    while pending:
        current = pending.pop()
        if id(current) in reached:
            continue
        reached.add(id(current))
        pending.extend(targets_by_caller.get(id(current), []))
    return reached


def message_of(caller_name: str, target_name: str) -> str:
    cycle = f"{caller_name} calls itself" if caller_name == target_name else f"{caller_name} calls {target_name}, which calls back into {caller_name}"
    return f"{cycle}; use a loop with an explicit stack"


def called_nodes_of(call: ast.Call) -> list[ast.expr]:
    is_iterating = isinstance(call.func, ast.Name) and call.func.id in ITERATING_CALL_NAMES
    return [call.func, *call.args[:1]] if is_iterating else [call.func]


def resolved_calls(placements: list[Placement]) -> list[Call]:
    lexical, members = declared_names(placements)
    calls: list[Call] = []
    for placement in placements:
        node = placement.node
        if not isinstance(node, ast.Call) or placement.function is None:
            continue
        targets = [target_of(called, placement, lexical, members) for called in called_nodes_of(node)]
        calls.extend((placement.function, target, node.lineno) for target in targets if target is not None)
    return sorted(calls, key=lambda call: call[2])


def recursive_calls(placements: list[Placement]) -> list[dict[str, object]]:
    if sum(isinstance(placement.node, FUNCTION_TYPES) for placement in placements) > MAX_FUNCTIONS_PER_FILE:
        raise ValueError(f"more than {MAX_FUNCTIONS_PER_FILE} functions")
    calls = resolved_calls(placements)
    targets_by_caller: dict[int, list[Function]] = {}
    for caller, target, _ in calls:
        targets_by_caller.setdefault(id(caller), []).append(target)
    reached_by_target = {id(target): reachable_from(target, targets_by_caller) for _, target, _ in calls}
    return [
        {"line": line, "message": message_of(caller.name, target.name)}
        for caller, target, line in calls
        if caller is target or id(caller) in reached_by_target[id(target)]
    ]


def bound_name_and_line_of(node: ast.AST) -> tuple[str | None, int]:
    if isinstance(node, (*NAMED_TYPES, *CAPTURE_TYPES)):
        return node.name, node.lineno
    if isinstance(node, ast.MatchMapping):
        return node.rest, node.lineno
    if isinstance(node, (ast.alias, ast.Name)):
        return bound_name_of(node), node.lineno
    return None, 0


def bindings_in(placements: list[Placement]) -> list[Binding]:
    bindings = []
    for placement in placements:
        node = placement.node
        if isinstance(node, ast.arg):
            bindings.append(Binding(placement.scopes, node.arg, node.lineno, True))
            continue
        name, line = bound_name_and_line_of(node)
        if name is not None and placement.class_body is None:
            bindings.append(Binding(placement.scopes, name, line, False))
    return sorted(bindings, key=lambda binding: binding.line)


def names_declared_elsewhere(placements: list[Placement], declaration: type[ast.Global] | type[ast.Nonlocal]) -> set[tuple[int, str]]:
    return {(id(placement.scopes[0]), name) for placement in placements if isinstance(placement.node, declaration) for name in placement.node.names}


def owning_scopes(binding: Binding, nonlocal_names: set[tuple[int, str]], bound_names: set[tuple[int, str]]) -> tuple[Scope, ...]:
    if (id(binding.scopes[0]), binding.name) not in nonlocal_names:
        return binding.scopes
    owners = [index for index, scope in enumerate(binding.scopes) if (id(scope), binding.name) in bound_names - nonlocal_names]
    return binding.scopes[owners[0]:] if owners else binding.scopes


def rebound_names(placements: list[Placement]) -> list[dict[str, object]]:
    global_names = names_declared_elsewhere(placements, ast.Global)
    nonlocal_names = names_declared_elsewhere(placements, ast.Nonlocal)
    bindings = [binding for binding in bindings_in(placements) if (id(binding.scopes[0]), binding.name) not in global_names]
    bound_names = {(id(binding.scopes[0]), binding.name) for binding in bindings}
    parameters = {(id(binding.scopes[0]), binding.name) for binding in bindings if binding.is_parameter}
    rows: dict[tuple[str, int, str], dict[str, object]] = {}
    for binding in bindings:
        scopes = owning_scopes(binding, nonlocal_names, bound_names)
        key = (id(scopes[0]), binding.name)
        if not binding.is_parameter and key in parameters:
            rows.setdefault(("house(no-param-reassign)", *key), {"line": binding.line, "message": f"{binding.name} is a parameter; give the new value its own name"})
        is_shadowing = any((id(outer_scope), binding.name) in bound_names - nonlocal_names for outer_scope in scopes[1:])
        if is_shadowing and binding.name not in CONVENTIONAL_NAMES:
            rows.setdefault(("house(no-shadow)", *key), {"line": binding.line, "message": f"{binding.name} is already bound in an outer scope; rename one"})
    return [{"rule": rule, **row} for (rule, _, _), row in rows.items()]


def nested_ternaries(placements: list[Placement]) -> list[dict[str, object]]:
    ternaries = [placement.node for placement in placements if isinstance(placement.node, ast.IfExp)]
    nested = [branch for ternary in ternaries for branch in (ternary.body, ternary.orelse) if isinstance(branch, ast.IfExp)]
    return [{"rule": "house(no-nested-ternary)", "line": branch.lineno, "message": "nested ternary; return early or use a lookup"} for branch in nested]


def is_declaration(statement: ast.stmt) -> bool:
    is_docstring = isinstance(statement, ast.Expr) and isinstance(statement.value, ast.Constant)
    return is_docstring or isinstance(statement, (ast.Assign, ast.AnnAssign))


def is_main_guard(condition: ast.expr) -> bool:
    return isinstance(condition, ast.Compare) and isinstance(condition.left, ast.Name) and condition.left.id == "__name__"


def wrapped_bodies(placements: list[Placement]) -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    for placement in placements:
        if not isinstance(placement.node, BODY_OWNER_TYPES):
            continue
        *earlier, last = placement.node.body
        if not isinstance(last, ast.If) or last.orelse or len(last.body) < FEWEST_WRAPPED_STATEMENTS or is_main_guard(last.test):
            continue
        if all(is_declaration(statement) for statement in earlier):
            rows.append({"rule": "house(no-wrapped-body)", "line": last.lineno, "message": "the whole body sits in one if; invert it and return or continue first"})
    return rows


def nodes_run_by(statements: list[ast.stmt]) -> list[ast.AST]:
    found: list[ast.AST] = []
    pending: list[ast.AST] = list(statements)
    while pending:
        node = pending.pop()
        found.append(node)
        if not isinstance(node, (*FUNCTION_TYPES, ast.Lambda, ast.ClassDef)):
            pending.extend(ast.iter_child_nodes(node))
    return found


def names_changed_by(nodes: list[ast.AST]) -> set[str]:
    return {node.id for node in nodes if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store)}


def is_exit(node: ast.AST) -> bool:
    return isinstance(node, EXIT_TYPES) or (isinstance(node, ast.Call) and ast.unparse(node.func) in EXIT_CALLS)


def position_of(node: ast.AST) -> tuple[int, int]:
    return getattr(node, "lineno", 0), getattr(node, "col_offset", 0)


def names_read_in(node: ast.AST) -> set[str]:
    return {part.id for part in ast.walk(node) if isinstance(part, ast.Name)}


def awaited_names_of(condition: ast.expr) -> set[str]:
    negated = [node.operand for node in ast.walk(condition) if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not)]
    compared = [node.left for node in ast.walk(condition) if isinstance(node, ast.Compare) and isinstance(node.ops[0], (ast.Is, ast.Eq))]
    return {node.id for node in [*negated, *compared] if isinstance(node, ast.Name)}


def is_harmless(call: ast.Call, condition_names: set[str]) -> bool:
    if isinstance(call.func, ast.Attribute):
        return isinstance(call.func.value, ast.Name) and call.func.value.id in condition_names
    return isinstance(call.func, ast.Name) and hasattr(builtins, call.func.id) and call.func.id not in RISKY_BUILTINS


def first_risk_in(nodes: list[ast.AST], condition_names: set[str]) -> tuple[int, int]:
    awaits = [position_of(node) for node in nodes if isinstance(node, ast.Await)]
    calls = [position_of(node) for node in nodes if isinstance(node, ast.Call) and not is_harmless(node, condition_names)]
    return min(awaits or calls or [(sys.maxsize, 0)])


def guards_in(nodes: list[ast.AST]) -> dict[int, list[ast.If]]:
    guarded_by: dict[int, list[ast.If]] = {}
    for guard in nodes:
        if not isinstance(guard, ast.If):
            continue
        for inner in nodes_run_by([*guard.body, *guard.orelse]):
            guarded_by.setdefault(id(inner), []).append(guard)
    return guarded_by


def breaks_of(loop: ast.While) -> list[ast.AST]:
    found: list[ast.AST] = []
    pending: list[ast.AST] = list(loop.body)
    while pending:
        node = pending.pop()
        if isinstance(node, ast.Break):
            found.append(node)
        is_inner_loop = isinstance(node, (ast.For, ast.AsyncFor, ast.While))
        pending.extend(node.orelse if is_inner_loop else ast.iter_child_nodes(node))
    return found


def names_changed_in(change: Change) -> set[str]:
    targets = change.targets if isinstance(change, ast.Assign) else [change.target]
    return names_changed_by([part for target in targets for part in ast.walk(target)])


def needs_success(change: Change, attempt: Attempt) -> bool:
    end = (change.end_lineno or change.lineno, change.end_col_offset or change.col_offset)
    if isinstance(change, ast.AugAssign) or end <= attempt.first_risk:
        return False
    is_awaited = bool(names_changed_in(change) & attempt.awaited_names)
    return is_awaited or not (change is attempt.advancing or id(change) in attempt.guarded_by)


def is_reached_after_failure(exit_node: ast.AST, attempt: Attempt) -> bool:
    guards = attempt.guarded_by.get(id(exit_node), [])
    is_capped = any(names_read_in(guard.test) & attempt.stepped_names for guard in guards)
    return position_of(exit_node) < attempt.first_risk or is_capped or (bool(guards) and not attempt.awaited_names)


def attempt_in(statement: "ast.Try | ast.TryStar", loop: ast.While, inside: list[ast.AST]) -> Attempt:
    condition_names = names_read_in(loop.test)
    stepped = [node.target for node in nodes_run_by(loop.body) if isinstance(node, ast.AugAssign)]
    return Attempt(
        condition_names=condition_names,
        awaited_names=awaited_names_of(loop.test),
        stepped_names=names_changed_by(list(stepped)),
        first_risk=first_risk_in(inside, condition_names),
        advancing=statement.body[0] if len(statement.body) > 1 else None,
        guarded_by=guards_in(inside),
    )


def ends_only_inside(statement: "ast.Try | ast.TryStar", loop: ast.While) -> bool:
    if not statement.handlers:
        return False
    inside = nodes_run_by([*statement.body, *statement.orelse])
    inside_ids = {id(node) for node in inside}
    attempt = attempt_in(statement, loop, inside)
    outside = [node for node in nodes_run_by(loop.body) if id(node) not in inside_ids]
    exits = [*breaks_of(loop), *(node for node in [*outside, *inside] if is_exit(node) and not isinstance(node, ast.Break))]
    if any(id(node) not in inside_ids or (not isinstance(node, ast.Raise) and is_reached_after_failure(node, attempt)) for node in exits):
        return False
    changes = [node for node in inside if isinstance(node, CHANGE_TYPES) and names_changed_in(node) & attempt.condition_names]
    changed_names = names_changed_by(inside)
    is_changed_outside = bool(attempt.condition_names & names_changed_by(outside))
    return not is_changed_outside and attempt.condition_names <= changed_names and all(needs_success(change, attempt) for change in changes)


def names_shared_by_functions(placements: list[Placement]) -> dict[str, set[int]]:
    sharers: dict[str, set[int]] = {}
    for placement in placements:
        shared = placement.node.names if isinstance(placement.node, (ast.Global, ast.Nonlocal)) else []
        for name in shared:
            sharers.setdefault(name, set()).add(id(placement.function))
    return sharers


def uncapped_retries(placements: list[Placement]) -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    sharers = names_shared_by_functions(placements)
    for placement in placements:
        loop = placement.node
        if not isinstance(loop, ast.While) or any(isinstance(node, CHANGING_CONDITION_TYPES) for node in ast.walk(loop.test)):
            continue
        condition_names = names_read_in(loop.test)
        if not condition_names or any(sharers.get(name, set()) - {id(placement.function)} for name in condition_names):
            continue
        attempts = [node for node in nodes_run_by(loop.body) if isinstance(node, TRY_TYPES)]
        if any(ends_only_inside(statement, loop) for statement in attempts):
            rows.append({"rule": "house(no-uncapped-retry)", "line": loop.lineno, "message": "the loop ends only when its try succeeds; count the attempts and stop at a cap"})
    return rows


def scanned_file(file_path: str) -> list[dict[str, object]]:
    try:
        with open(file_path, "rb") as source_file:
            placements = placements_in(ast.parse(source_file.read()))
        rows = [*recursive_calls(placements), *rebound_names(placements), *nested_ternaries(placements), *wrapped_bodies(placements), *uncapped_retries(placements)]
        return [{**row, "path": file_path} for row in rows]
    except (SyntaxError, ValueError, RecursionError, MemoryError) as unread:
        return [{"unread": f"{file_path}: {unread}"}]


def main() -> None:
    json.dump([row for file_path in sys.argv[1:] for row in scanned_file(file_path)], sys.stdout)


main()
