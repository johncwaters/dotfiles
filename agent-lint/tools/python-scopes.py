import ast
import json
import sys
from typing import NamedTuple

FUNCTION_TYPES = (ast.FunctionDef, ast.AsyncFunctionDef)
RECEIVER_NAMES = {"self", "cls"}
ITERATING_CALL_NAMES = {"map", "filter"}
NAMED_TYPES = (*FUNCTION_TYPES, ast.ClassDef, ast.ExceptHandler)
COMPREHENSION_TYPES = (ast.ListComp, ast.SetComp, ast.DictComp, ast.GeneratorExp)
CAPTURE_TYPES = (ast.MatchAs, ast.MatchStar)
CONVENTIONAL_NAMES = {"_", *RECEIVER_NAMES}

Function = ast.FunctionDef | ast.AsyncFunctionDef
Scope = ast.Module | Function | ast.Lambda | ast.ListComp | ast.SetComp | ast.DictComp | ast.GeneratorExp
LexicalNames = dict[tuple[int, str], Function | None]
MemberNames = dict[tuple[int, str], Function]
ScopedNames = set[tuple[int, str]]
Call = tuple[Function, Function, int]


class Declarations(NamedTuple):
    lexical: LexicalNames
    members: MemberNames
    parameters: ScopedNames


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


def parameter_names(node: ast.AST) -> set[str]:
    if not isinstance(node, (*FUNCTION_TYPES, ast.Lambda)):
        return set()
    arguments = node.args
    listed = [*arguments.posonlyargs, *arguments.args, *arguments.kwonlyargs, arguments.vararg, arguments.kwarg]
    return {argument.arg for argument in listed if argument is not None}


def bound_name_of(node: ast.AST) -> str | None:
    if isinstance(node, ast.alias):
        return node.asname or node.name.split(".")[0]
    return node.id if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store) else None


def declared_names(placements: list[Placement]) -> Declarations:
    lexical: LexicalNames = {}
    members: MemberNames = {}
    parameters: ScopedNames = set()
    for placement in placements:
        node = placement.node
        parameters.update((id(node), name) for name in parameter_names(node))
        if isinstance(node, FUNCTION_TYPES) and placement.class_body is not None:
            members[(id(placement.class_body), node.name)] = node
            continue
        if isinstance(node, FUNCTION_TYPES):
            lexical[(id(placement.scopes[0]), node.name)] = node
            continue
        bound_name = bound_name_of(node)
        if bound_name is not None and placement.class_body is None:
            lexical.setdefault((id(placement.scopes[0]), bound_name), None)
    return Declarations(lexical, members, parameters)


def lexical_target(name: str, scopes: tuple[Scope, ...], declarations: Declarations) -> Function | None:
    for scope in scopes:
        if (id(scope), name) in declarations.parameters:
            return None
        if (id(scope), name) in declarations.lexical:
            return declarations.lexical[(id(scope), name)]
    return None


def target_of(callee: ast.expr, placement: Placement, declarations: Declarations) -> Function | None:
    if isinstance(callee, ast.Name):
        return lexical_target(callee.id, placement.scopes, declarations)
    if not isinstance(callee, ast.Attribute) or not isinstance(callee.value, ast.Name):
        return None
    if placement.receiver_class is None or callee.value.id not in {*RECEIVER_NAMES, placement.receiver_class.name}:
        return None
    return declarations.members.get((id(placement.receiver_class), callee.attr))


def neighbours_of(edges: list[tuple[int, int]]) -> dict[int, list[int]]:
    neighbours: dict[int, list[int]] = {}
    for start, end in edges:
        neighbours.setdefault(start, []).append(end)
    return neighbours


def finish_order(edges: list[tuple[int, int]]) -> list[int]:
    targets_by_caller = neighbours_of(edges)
    seen: set[int] = set()
    finished: list[int] = []
    for start, _ in edges:
        waiting = [(start, False)]
        while waiting:
            function_id, is_finished = waiting.pop()
            if is_finished:
                finished.append(function_id)
                continue
            if function_id in seen:
                continue
            seen.add(function_id)
            waiting.append((function_id, True))
            waiting.extend((target_id, False) for target_id in targets_by_caller.get(function_id, []))
    return finished


def circle_by_function(edges: list[tuple[int, int]]) -> dict[int, int]:
    callers_by_target = neighbours_of([(target_id, caller_id) for caller_id, target_id in edges])
    circles: dict[int, int] = {}
    for root_id in reversed(finish_order(edges)):
        waiting = [root_id]
        while waiting:
            function_id = waiting.pop()
            if function_id in circles:
                continue
            circles[function_id] = root_id
            waiting.extend(callers_by_target.get(function_id, []))
    return circles


def message_of(caller_name: str, target_name: str) -> str:
    cycle = f"{caller_name} calls itself" if caller_name == target_name else f"{caller_name} calls {target_name}, which calls back into {caller_name}"
    return f"{cycle}; use a loop with an explicit stack"


def called_nodes_of(call: ast.Call) -> list[ast.expr]:
    is_iterating = isinstance(call.func, ast.Name) and call.func.id in ITERATING_CALL_NAMES
    return [call.func, *call.args[:1]] if is_iterating else [call.func]


def resolved_calls(placements: list[Placement]) -> list[Call]:
    declarations = declared_names(placements)
    calls: list[Call] = []
    for placement in placements:
        node = placement.node
        if not isinstance(node, ast.Call) or placement.function is None:
            continue
        targets = [target_of(called, placement, declarations) for called in called_nodes_of(node)]
        calls.extend((placement.function, target, node.lineno) for target in targets if target is not None)
    return sorted(calls, key=lambda call: call[2])


def recursive_calls(placements: list[Placement]) -> list[dict[str, object]]:
    calls = resolved_calls(placements)
    circles = circle_by_function([(id(caller), id(target)) for caller, target, _ in calls])
    return [
        {"rule": "house(no-recursion)", "line": line, "message": message_of(caller.name, target.name)}
        for caller, target, line in calls
        if circles[id(caller)] == circles[id(target)]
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


def names_declared_elsewhere(placements: list[Placement], declaration: type[ast.Global] | type[ast.Nonlocal]) -> ScopedNames:
    return {(id(placement.scopes[0]), name) for placement in placements if isinstance(placement.node, declaration) for name in placement.node.names}


def owning_scopes(binding: Binding, nonlocal_names: ScopedNames, own_names: ScopedNames) -> tuple[Scope, ...]:
    if (id(binding.scopes[0]), binding.name) not in nonlocal_names:
        return binding.scopes
    owners = [index for index, scope in enumerate(binding.scopes) if (id(scope), binding.name) in own_names]
    return binding.scopes[owners[0]:] if owners else binding.scopes


def rebound_names(placements: list[Placement]) -> list[dict[str, object]]:
    global_names = names_declared_elsewhere(placements, ast.Global)
    nonlocal_names = names_declared_elsewhere(placements, ast.Nonlocal)
    bindings = [binding for binding in bindings_in(placements) if (id(binding.scopes[0]), binding.name) not in global_names]
    own_names = {(id(binding.scopes[0]), binding.name) for binding in bindings} - nonlocal_names
    parameters = {(id(binding.scopes[0]), binding.name) for binding in bindings if binding.is_parameter}
    rows: dict[tuple[str, int, str], dict[str, object]] = {}
    for binding in bindings:
        scopes = owning_scopes(binding, nonlocal_names, own_names)
        key = (id(scopes[0]), binding.name)
        if not binding.is_parameter and key in parameters:
            rows.setdefault(("house(no-param-reassign)", *key), {"line": binding.line, "message": f"{binding.name} is a parameter; give the new value its own name"})
        is_shadowing = any((id(outer_scope), binding.name) in own_names for outer_scope in scopes[1:])
        if is_shadowing and binding.name not in CONVENTIONAL_NAMES:
            rows.setdefault(("house(no-shadow)", *key), {"line": binding.line, "message": f"{binding.name} is already bound in an outer scope; rename one"})
    return [{"rule": rule, **row} for (rule, _, _), row in rows.items()]


def nested_ternaries(placements: list[Placement]) -> list[dict[str, object]]:
    ternaries = [placement.node for placement in placements if isinstance(placement.node, ast.IfExp)]
    nested = [branch for ternary in ternaries for branch in (ternary.body, ternary.orelse) if isinstance(branch, ast.IfExp)]
    return [{"rule": "house(no-nested-ternary)", "line": branch.lineno, "message": "nested ternary; return early or use a lookup"} for branch in nested]


def scanned_file(file_path: str) -> list[dict[str, object]]:
    try:
        with open(file_path, "rb") as source_file:
            placements = placements_in(ast.parse(source_file.read()))
        rows = [*recursive_calls(placements), *rebound_names(placements), *nested_ternaries(placements)]
        return [{**row, "path": file_path} for row in rows]
    except (SyntaxError, ValueError, RecursionError, MemoryError) as unread:
        return [{"path": file_path, "unread": f"{file_path}: {unread}"}]


def main() -> None:
    json.dump([row for file_path in sys.argv[1:] for row in scanned_file(file_path)], sys.stdout)


main()
