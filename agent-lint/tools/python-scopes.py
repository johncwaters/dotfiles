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
TREE_LINK_NAMES = {"left", "right", "next", "prev", "previous", "parent", "child", "children", "neighbor", "neighbors", "neighbour", "neighbours", "sibling", "siblings"}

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
    aliases: dict[tuple[int, str], Function]
    callable_params: dict[int, tuple[list[int], set[str], bool]]
    own_fields: dict[int, set[str]]
    own_vars: dict[int, set[str]]
    class_names: set[str]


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


def annotation_mentions(annotation: ast.expr | None, class_name: str) -> bool:
    if annotation is None:
        return False
    pending: list[ast.AST] = [annotation]
    while pending:
        current = pending.pop()
        if isinstance(current, ast.Name) and current.id in {class_name, "Self"}:
            return True
        if isinstance(current, ast.Constant) and isinstance(current.value, str) and class_name in current.value:
            return True
        pending.extend(ast.iter_child_nodes(current))
    return False


def callable_param_spec(node: Function, is_method: bool) -> tuple[list[str], set[str], bool]:
    arguments = node.args
    positional = [argument.arg for argument in [*arguments.posonlyargs, *arguments.args]]
    keyword_eligible = {argument.arg for argument in [*arguments.args, *arguments.kwonlyargs]}
    is_static = any(isinstance(dec, ast.Name) and dec.id == "staticmethod" for dec in node.decorator_list)
    return positional, keyword_eligible, is_method and not is_static


def collect_callable_params(placements: list[Placement]) -> dict[int, tuple[list[int], set[str], bool]]:
    specs_by_function: dict[int, tuple[list[str], set[str], bool]] = {}
    for declared in placements:
        if isinstance(declared.node, FUNCTION_TYPES):
            specs_by_function[id(declared.node)] = callable_param_spec(declared.node, declared.class_body is not None)
    callable_params: dict[int, tuple[list[int], set[str], bool]] = {}
    for entry in placements:
        node = entry.node
        if not isinstance(node, ast.Call) or entry.function is None or not isinstance(node.func, ast.Name):
            continue
        spec = specs_by_function.get(id(entry.function))
        if spec is None:
            continue
        positional, keyword_eligible, drops_receiver = spec
        slots, keywords, _ = callable_params.setdefault(id(entry.function), ([], set(), drops_receiver))
        if node.func.id in positional:
            slot = positional.index(node.func.id)
            if slot not in slots:
                slots.append(slot)
        if node.func.id in keyword_eligible:
            keywords.add(node.func.id)
    return callable_params


def record_method_own_params(node: Function, owner: ast.ClassDef, own_fields: dict[int, set[str]], own_vars: dict[int, set[str]]) -> None:
    for argument in [*node.args.posonlyargs, *node.args.args, *node.args.kwonlyargs]:
        if not annotation_mentions(argument.annotation, owner.name):
            continue
        own_vars.setdefault(id(node), set()).add(argument.arg)
        if node.name == "__init__":
            own_fields.setdefault(id(owner), set()).add(argument.arg)


def collect_own_types(placements: list[Placement]) -> tuple[dict[int, set[str]], dict[int, set[str]]]:
    own_fields: dict[int, set[str]] = {}
    own_vars: dict[int, set[str]] = {}
    for entry in placements:
        node = entry.node
        if isinstance(node, ast.AnnAssign) and entry.class_body is not None and isinstance(node.target, ast.Name):
            if annotation_mentions(node.annotation, entry.class_body.name):
                own_fields.setdefault(id(entry.class_body), set()).add(node.target.id)
        if isinstance(node, FUNCTION_TYPES) and entry.receiver_class is not None:
            record_method_own_params(node, entry.receiver_class, own_fields, own_vars)
    return own_fields, own_vars


def is_own_receiver(expr: ast.expr, placement: Placement, declarations: Declarations) -> bool:
    owner = placement.receiver_class
    if owner is None or placement.function is None:
        return False
    own_vars = declarations.own_vars.get(id(placement.function), set())
    own_fields = declarations.own_fields.get(id(owner), set()) | TREE_LINK_NAMES
    current: ast.expr = expr
    for _ in range(8):
        if isinstance(current, ast.Subscript):
            current = current.value
            continue
        if isinstance(current, ast.Name):
            return current.id in {*RECEIVER_NAMES, owner.name, *own_vars}
        if isinstance(current, ast.Attribute) and current.attr in own_fields:
            current = current.value
            continue
        return False
    return False


def record_dynamic_own_vars(placements: list[Placement], declarations: Declarations) -> None:
    for entry in placements:
        node = entry.node
        if entry.function is None or entry.receiver_class is None:
            continue
        if isinstance(node, ast.For) and isinstance(node.target, ast.Name) and is_own_receiver(node.iter, entry, declarations):
            declarations.own_vars.setdefault(id(entry.function), set()).add(node.target.id)
        if isinstance(node, ast.Assign) and is_own_receiver(node.value, entry, declarations):
            for target in node.targets:
                if isinstance(target, ast.Name):
                    declarations.own_vars.setdefault(id(entry.function), set()).add(target.id)


def declared_names(placements: list[Placement]) -> Declarations:
    lexical: LexicalNames = {}
    members: MemberNames = {}
    parameters: ScopedNames = set()
    for entry in placements:
        node = entry.node
        parameters.update((id(node), name) for name in parameter_names(node))
        if isinstance(node, FUNCTION_TYPES) and entry.class_body is not None:
            members[(id(entry.class_body), node.name)] = node
            continue
        if isinstance(node, FUNCTION_TYPES):
            lexical[(id(entry.scopes[0]), node.name)] = node
            continue
        bound_name = bound_name_of(node)
        if bound_name is not None and entry.class_body is None:
            lexical.setdefault((id(entry.scopes[0]), bound_name), None)
    own_fields, own_vars = collect_own_types(placements)
    class_names = {placed.node.name for placed in placements if isinstance(placed.node, ast.ClassDef)}
    declarations = Declarations(lexical, members, parameters, {}, collect_callable_params(placements), own_fields, own_vars, class_names)
    record_dynamic_own_vars(placements, declarations)
    record_aliases(placements, declarations)
    return declarations


def lexical_target(name: str, scopes: tuple[Scope, ...], declarations: Declarations) -> Function | None:
    for scope in scopes:
        if (id(scope), name) in declarations.parameters:
            return None
        if (id(scope), name) in declarations.aliases:
            return declarations.aliases[(id(scope), name)]
        if (id(scope), name) in declarations.lexical:
            return declarations.lexical[(id(scope), name)]
    return None


def unwrap_callee(callee: ast.expr) -> ast.expr:
    current = callee
    for _ in range(8):
        if isinstance(current, ast.Attribute) and current.attr == "__call__":
            current = current.value
            continue
        if isinstance(current, ast.Call) and isinstance(current.func, (ast.Name, ast.Attribute)):
            callee_name = current.func.attr if isinstance(current.func, ast.Attribute) else current.func.id
            if callee_name == "partial" and current.args:
                current = current.args[0]
                continue
        break
    return current


def target_of(callee: ast.expr, placement: Placement, declarations: Declarations) -> Function | None:
    node = unwrap_callee(callee)
    if isinstance(node, ast.Name):
        return lexical_target(node.id, placement.scopes, declarations)
    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "getattr" and len(node.args) >= 2:
        if isinstance(node.args[1], ast.Constant) and isinstance(node.args[1].value, str) and is_own_receiver(node.args[0], placement, declarations):
            return declarations.members.get((id(placement.receiver_class), node.args[1].value))
    if isinstance(node, ast.Attribute) and placement.receiver_class is not None and is_own_receiver(node.value, placement, declarations):
        return declarations.members.get((id(placement.receiver_class), node.attr))
    return None


def record_aliases(placements: list[Placement], declarations: Declarations) -> None:
    for entry in placements:
        node = entry.node
        if not isinstance(node, ast.Assign) or entry.class_body is not None:
            continue
        resolved = target_of(node.value, entry, declarations)
        if resolved is None:
            continue
        for target in node.targets:
            if isinstance(target, ast.Name):
                declarations.aliases[(id(entry.scopes[0]), target.id)] = resolved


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


def called_nodes_of(call: ast.Call, direct_target: Function | None, declarations: Declarations) -> list[ast.expr]:
    nodes: list[ast.expr] = [call.func]
    if isinstance(call.func, ast.Name) and call.func.id in ITERATING_CALL_NAMES and call.args:
        nodes.append(call.args[0])
    if direct_target is None:
        return nodes
    spec = declarations.callable_params.get(id(direct_target))
    if spec is None:
        return nodes
    slots, keywords, drops_receiver = spec
    is_bound = drops_receiver and isinstance(call.func, ast.Attribute) and not (isinstance(call.func.value, ast.Name) and call.func.value.id in declarations.class_names)
    offset = 1 if is_bound else 0
    for slot in slots:
        arg_index = slot - offset
        if 0 <= arg_index < len(call.args):
            nodes.append(call.args[arg_index])
    for keyword in call.keywords:
        if keyword.arg in keywords:
            nodes.append(keyword.value)
    return nodes


def resolved_calls(placements: list[Placement]) -> list[Call]:
    declarations = declared_names(placements)
    calls: list[Call] = []
    for entry in placements:
        node = entry.node
        if not isinstance(node, ast.Call) or entry.function is None:
            continue
        direct = target_of(node.func, entry, declarations)
        targets = [target_of(called, entry, declarations) for called in called_nodes_of(node, direct, declarations)]
        calls.extend((entry.function, target, node.lineno) for target in targets if target is not None)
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
    for entry in placements:
        node = entry.node
        if isinstance(node, ast.arg):
            bindings.append(Binding(entry.scopes, node.arg, node.lineno, True))
            continue
        name, line = bound_name_and_line_of(node)
        if name is not None and entry.class_body is None:
            bindings.append(Binding(entry.scopes, name, line, False))
    return sorted(bindings, key=lambda binding: binding.line)


def names_declared_elsewhere(placements: list[Placement], declaration: type[ast.Global] | type[ast.Nonlocal]) -> ScopedNames:
    return {(id(entry.scopes[0]), name) for entry in placements if isinstance(entry.node, declaration) for name in entry.node.names}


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
    ternaries = [entry.node for entry in placements if isinstance(entry.node, ast.IfExp)]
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
