import ast
import json
import sys
from typing import NamedTuple

FUNCTION_TYPES = (ast.FunctionDef, ast.AsyncFunctionDef)
RECEIVER_NAMES = {"self", "cls"}
ITERATING_CALL_NAMES = {"map", "filter"}
MAX_FUNCTIONS_PER_FILE = 2000

Function = ast.FunctionDef | ast.AsyncFunctionDef
Scope = ast.Module | ast.FunctionDef | ast.AsyncFunctionDef | ast.Lambda
LexicalNames = dict[tuple[int, str], Function | None]
MemberNames = dict[tuple[int, str], Function]
Call = tuple[Function, Function, int]


class Placement(NamedTuple):
    node: ast.AST
    function: Function | None
    scopes: tuple[Scope, ...]
    class_body: ast.ClassDef | None
    receiver_class: ast.ClassDef | None


def placement_inside(parent: Placement) -> Placement:
    node = parent.node
    if isinstance(node, ast.ClassDef):
        return parent._replace(class_body=node)
    if isinstance(node, FUNCTION_TYPES):
        return Placement(node, node, (node, *parent.scopes), None, parent.class_body or parent.receiver_class)
    if isinstance(node, ast.Lambda):
        return parent._replace(scopes=(node, *parent.scopes))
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
    if isinstance(scope, ast.Module):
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


def recursive_calls(tree: ast.Module) -> list[dict[str, object]]:
    placements = placements_in(tree)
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


def scanned_file(file_path: str) -> list[dict[str, object]]:
    try:
        with open(file_path, "rb") as source_file:
            tree = ast.parse(source_file.read())
        return [{**call, "path": file_path} for call in recursive_calls(tree)]
    except (SyntaxError, ValueError, RecursionError, MemoryError) as unread:
        return [{"unread": f"{file_path}: {unread}"}]


def main() -> None:
    json.dump([row for file_path in sys.argv[1:] for row in scanned_file(file_path)], sys.stdout)


main()
