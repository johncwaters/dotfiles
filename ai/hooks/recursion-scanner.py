import ast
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

Function = ast.FunctionDef | ast.AsyncFunctionDef
Scope = ast.Module | Function | ast.Lambda | ast.ListComp | ast.SetComp | ast.DictComp | ast.GeneratorExp
LexicalNames = dict[tuple[int, str], Function | None]
MemberNames = dict[tuple[int, str], Function]
Call = tuple[Function, Function, int]


class Binding(NamedTuple):
    scopes: tuple["Scope", ...]
    name: str
    line: int
    is_parameter: bool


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


def scanned_file(file_path: str) -> list[dict[str, object]]:
    try:
        with open(file_path, "rb") as source_file:
            placements = placements_in(ast.parse(source_file.read()))
        rows = [*recursive_calls(placements), *rebound_names(placements), *nested_ternaries(placements), *wrapped_bodies(placements)]
        return [{**row, "path": file_path} for row in rows]
    except (SyntaxError, ValueError, RecursionError, MemoryError) as unread:
        return [{"unread": f"{file_path}: {unread}"}]


def main() -> None:
    json.dump([row for file_path in sys.argv[1:] for row in scanned_file(file_path)], sys.stdout)


main()
