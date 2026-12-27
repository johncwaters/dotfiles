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
STD_TYPING_MODULES = {"typing", "typing_extensions", "collections", "collections.abc", "builtins"}
WRAPPER_TYPES = {"Optional", "Annotated", "ClassVar", "Final"}
COLLECTION_TYPES = {"list", "List", "set", "Set", "frozenset", "FrozenSet", "Sequence", "MutableSequence", "Iterable", "Iterator", "Collection", "AbstractSet", "MutableSet", "deque", "Deque"}
MAP_VALUE_TYPES = {"dict", "Dict", "Mapping", "MutableMapping", "defaultdict", "DefaultDict", "ChainMap"}
COPY_WRAPPERS = {"list", "tuple", "set", "frozenset", "deque"}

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
    own_fields: dict[int, dict[str, str]]
    own_vars: dict[int, dict[str, str]]
    class_names: set[str]


class Binding(NamedTuple):
    scopes: tuple["Scope", ...]
    name: str
    line: int
    is_parameter: bool
    loop_id: int | None
    enclosing_loops: tuple[int, ...]
    is_comp_target: bool
    import_target: tuple[object, ...] | None

class Placement(NamedTuple):
    node: ast.AST
    function: Function | None
    scopes: tuple[Scope, ...]
    class_body: ast.ClassDef | None
    receiver_class: ast.ClassDef | None
    enclosing_loops: tuple[int, ...] = ()
    loop_target_id: int | None = None
    is_comp_target: bool = False
    import_node: ast.Import | ast.ImportFrom | None = None

def placement_inside(parent: Placement) -> Placement:
    node = parent.node
    if isinstance(node, ast.ClassDef):
        return parent._replace(class_body=node, loop_target_id=None, is_comp_target=False, import_node=None)
    if isinstance(node, FUNCTION_TYPES):
        return Placement(node, node, (node, *parent.scopes), None, parent.class_body or parent.receiver_class, parent.enclosing_loops)
    if isinstance(node, (ast.Lambda, *COMPREHENSION_TYPES)):
        return parent._replace(scopes=(node, *parent.scopes), class_body=None, loop_target_id=None, is_comp_target=False, import_node=None)
    if isinstance(node, ast.NamedExpr):
        depth = next(index for index, scope in enumerate(parent.scopes) if not isinstance(scope, COMPREHENSION_TYPES))
        return parent._replace(scopes=parent.scopes[depth:], loop_target_id=None, is_comp_target=False, import_node=None)
    return parent._replace(import_node=node if isinstance(node, (ast.Import, ast.ImportFrom)) else None)

def child_placements_of(current: Placement, inside: Placement) -> list[Placement]:
    node, plain = current.node, inside._replace(loop_target_id=None, is_comp_target=False)
    if isinstance(node, (ast.For, ast.AsyncFor)):
        in_loop = (*inside.enclosing_loops, id(node))
        return [plain._replace(node=node.iter), plain._replace(node=node.target, enclosing_loops=in_loop, loop_target_id=id(node)), *(plain._replace(node=stmt, enclosing_loops=in_loop) for stmt in (*node.body, *node.orelse))]
    if isinstance(node, ast.ExceptHandler):
        in_handler = (*inside.enclosing_loops, id(node))
        head = [plain._replace(node=node.type)] if node.type is not None else []
        return [*head, *(plain._replace(node=stmt, enclosing_loops=in_handler) for stmt in node.body)]
    if isinstance(node, COMPREHENSION_TYPES) and node.generators:
        first, outer_plain = node.generators[0], current._replace(loop_target_id=None, is_comp_target=False, import_node=None)
        elements = [node.key, node.value] if isinstance(node, ast.DictComp) else [node.elt]
        return [outer_plain._replace(node=first.iter), plain._replace(node=first.target, is_comp_target=True), *(plain._replace(node=guard) for guard in first.ifs), *(plain._replace(node=gen) for gen in node.generators[1:]), *(plain._replace(node=part) for part in elements)]
    if isinstance(node, ast.comprehension):
        return [plain._replace(node=node.iter), plain._replace(node=node.target, is_comp_target=True), *(plain._replace(node=guard) for guard in node.ifs)]
    return [inside._replace(node=child) for child in ast.iter_child_nodes(node)]

def placements_in(tree: ast.Module) -> list[Placement]:
    placements, pending = [], [Placement(tree, None, (tree,), None, None)]
    while pending:
        current = pending.pop()
        placements.append(current)
        pending.extend(child_placements_of(current, placement_inside(current)))
    return placements

def parameter_names(node: ast.AST) -> set[str]:
    if not isinstance(node, (*FUNCTION_TYPES, ast.Lambda)):
        return set()
    arguments = node.args
    return {argument.arg for argument in (*arguments.posonlyargs, *arguments.args, *arguments.kwonlyargs, arguments.vararg, arguments.kwarg) if argument is not None}

def bound_name_of(node: ast.AST) -> str | None:
    if isinstance(node, ast.alias):
        return node.asname or node.name.split(".")[0]
    return node.id if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Store) else None

def std_type_name(node: ast.expr) -> tuple[str | None, bool]:
    if isinstance(node, ast.Name):
        return node.id, True
    parts, owner = ([node.attr], node.value) if isinstance(node, ast.Attribute) else ([], node)
    for _ in range(4):
        if isinstance(owner, ast.Attribute):
            parts.append(owner.attr)
            owner = owner.value
            continue
        return (parts[0], False) if parts and isinstance(owner, ast.Name) and ".".join(reversed([*parts[1:], owner.id])) in STD_TYPING_MODULES else (None, False)
    return None, False

def subscript_step(node: ast.Subscript, class_name: str, carried: str) -> tuple[str, list[tuple[ast.expr, str]]] | None:
    base, is_bare = std_type_name(node.value)
    if base is None:
        return None
    if is_bare and base in {class_name, "Self"}:
        return carried, []
    elts = list(node.slice.elts) if isinstance(node.slice, ast.Tuple) else [node.slice]
    if base in WRAPPER_TYPES and elts:
        return "", [(elts[0], carried)]
    if base == "Union":
        non_none = [elt for elt in elts if not (isinstance(elt, ast.Constant) and elt.value is None)]
        return ("", [(elt, carried) for elt in non_none]) if non_none else None
    if base in COLLECTION_TYPES:
        return "", [(node.slice, "collection")]
    if base in MAP_VALUE_TYPES and len(elts) >= 2:
        return "", [(elts[1], "collection")]
    if base in {"tuple", "Tuple"} and elts:
        items = [elts[0]] if len(elts) == 2 and isinstance(elts[1], ast.Constant) and elts[1].value is Ellipsis else elts
        return "", [(elt, "collection") for elt in items]
    return None

def own_type_kind(annotation: ast.expr | None, class_name: str) -> str | None:
    if annotation is None:
        return None
    pending, resolved = [(annotation, "direct")], None
    for _ in range(48):
        if not pending:
            return resolved
        current, carried = pending.pop()
        if isinstance(current, ast.Constant) and isinstance(current.value, str) and len(current.value) <= 256 and (class_name in current.value or "Self" in current.value):
            try:
                pending.append((ast.parse(current.value, mode="eval").body, carried))
            except (SyntaxError, ValueError, RecursionError, MemoryError):
                continue
            continue
        if (isinstance(current, ast.Name) and current.id in {class_name, "Self"}) or std_type_name(current) == ("Self", False):
            resolved = "collection" if "collection" in (resolved, carried) else carried
            continue
        if isinstance(current, ast.BinOp) and isinstance(current.op, ast.BitOr):
            pending.extend((part, carried) for part in (current.left, current.right) if not (isinstance(part, ast.Constant) and part.value is None))
            continue
        step = subscript_step(current, class_name, carried) if isinstance(current, ast.Subscript) else None
        if step is not None:
            if step[0]:
                resolved = "collection" if "collection" in (resolved, step[0]) else step[0]
            pending.extend(step[1])
    return resolved

def callable_param_spec(node: Function, is_method: bool) -> tuple[list[str], set[str], bool]:
    arguments = node.args
    positional = [argument.arg for argument in (*arguments.posonlyargs, *arguments.args)]
    keyword_eligible = {argument.arg for argument in (*arguments.args, *arguments.kwonlyargs)}
    is_static = any(isinstance(dec, ast.Name) and dec.id == "staticmethod" for dec in node.decorator_list)
    return positional, keyword_eligible, is_method and not is_static

def collect_callable_params(placements: list[Placement]) -> dict[int, tuple[list[int], set[str], bool]]:
    specs_by_function = {id(declared.node): callable_param_spec(declared.node, declared.class_body is not None) for declared in placements if isinstance(declared.node, FUNCTION_TYPES)}
    callable_params: dict[int, tuple[list[int], set[str], bool]] = {}
    for entry in placements:
        node = entry.node
        if not isinstance(node, ast.Call) or entry.function is None or not isinstance(node.func, ast.Name):
            continue
        if (spec := specs_by_function.get(id(entry.function))) is None:
            continue
        positional, keyword_eligible, drops_receiver = spec
        slots, keywords, _ = callable_params.setdefault(id(entry.function), ([], set(), drops_receiver))
        if node.func.id in positional and (slot := positional.index(node.func.id)) not in slots:
            slots.append(slot)
        if node.func.id in keyword_eligible:
            keywords.add(node.func.id)
    return callable_params

def collect_own_types(placements: list[Placement]) -> tuple[dict[int, dict[str, str]], dict[int, dict[str, str]]]:
    own_fields: dict[int, dict[str, str]] = {}
    own_vars: dict[int, dict[str, str]] = {}
    for entry in placements:
        node = entry.node
        if isinstance(node, ast.AnnAssign) and entry.class_body is not None and isinstance(node.target, ast.Name) and (kind := own_type_kind(node.annotation, entry.class_body.name)):
            own_fields.setdefault(id(entry.class_body), {})[node.target.id] = kind
        if isinstance(node, ast.AnnAssign) and entry.receiver_class is not None and entry.function is not None and (kind := own_type_kind(node.annotation, entry.receiver_class.name)):
            if isinstance(node.target, ast.Attribute) and isinstance(node.target.value, ast.Name) and node.target.value.id == "self":
                own_fields.setdefault(id(entry.receiver_class), {})[node.target.attr] = kind
            if isinstance(node.target, ast.Name):
                own_vars.setdefault(id(entry.function), {})[node.target.id] = kind
        if isinstance(node, FUNCTION_TYPES) and (owner := entry.class_body or entry.receiver_class) is not None:
            for argument in (*node.args.posonlyargs, *node.args.args, *node.args.kwonlyargs):
                if kind := own_type_kind(argument.annotation, owner.name):
                    own_vars.setdefault(id(node), {})[argument.arg] = kind
    return own_fields, own_vars

def base_own_kind(current: ast.expr, owner_name: str, own_vars: dict[str, str]) -> str | None:
    if isinstance(current, ast.Name):
        return "direct" if current.id in {*RECEIVER_NAMES, owner_name} else own_vars.get(current.id)
    return "direct" if isinstance(current, ast.Call) and isinstance(current.func, ast.Name) and current.func.id == owner_name else None

def expr_own_kind(expr: ast.expr, placement: Placement, declarations: Declarations) -> str | None:
    if placement.receiver_class is None or placement.function is None:
        return None
    own_fields, steps, current = declarations.own_fields.get(id(placement.receiver_class), {}), [], expr
    for _ in range(8):
        if isinstance(current, ast.Call) and len(current.args) == 1 and isinstance(current.func, ast.Name) and current.func.id in COPY_WRAPPERS:
            current = current.args[0]
            continue
        if isinstance(current, ast.Call) and not current.args and isinstance(current.func, ast.Attribute) and current.func.attr in {"copy", "values"}:
            current = current.func.value
            continue
        if isinstance(current, (ast.Subscript, ast.Attribute)):
            steps.append(("index", "") if isinstance(current, ast.Subscript) else ("field", current.attr))
            current = current.value
            continue
        break
    kind = base_own_kind(current, placement.receiver_class.name, declarations.own_vars.get(id(placement.function), {}))
    for step_kind, name in reversed(steps):
        if step_kind == "field" and kind == "direct":
            kind = own_fields.get(name)
            continue
        kind = "direct" if step_kind == "index" and kind == "collection" else None
    return kind

def record_dynamic_own_vars(placements: list[Placement], declarations: Declarations) -> None:
    ordered = list(reversed(placements))
    for entry in (*ordered, *ordered):
        node = entry.node
        if entry.function is None or entry.receiver_class is None:
            continue
        if isinstance(node, (ast.For, ast.comprehension)):
            if isinstance(node.target, ast.Name) and expr_own_kind(node.iter, entry, declarations) == "collection":
                declarations.own_vars.setdefault(id(entry.function), {})[node.target.id] = "direct"
            if isinstance(node.target, (ast.Tuple, ast.List)) and len(node.target.elts) == 2 and isinstance(node.target.elts[1], ast.Name) and isinstance(node.iter, ast.Call) and isinstance(node.iter.func, ast.Attribute) and node.iter.func.attr == "items" and expr_own_kind(node.iter.func.value, entry, declarations) == "collection":
                declarations.own_vars.setdefault(id(entry.function), {})[node.target.elts[1].id] = "direct"
        if isinstance(node, ast.Assign) and (kind := expr_own_kind(node.value, entry, declarations)) is not None:
            for target in node.targets:
                if isinstance(target, ast.Attribute) and isinstance(target.value, ast.Name) and target.value.id == "self":
                    declarations.own_fields.setdefault(id(entry.receiver_class), {})[target.attr] = kind
                if isinstance(target, ast.Name):
                    declarations.own_vars.setdefault(id(entry.function), {})[target.id] = kind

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
        if (bound_name := bound_name_of(node)) is not None and entry.class_body is None:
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
        if isinstance(node.args[1], ast.Constant) and isinstance(node.args[1].value, str) and expr_own_kind(node.args[0], placement, declarations) == "direct":
            return declarations.members.get((id(placement.receiver_class), node.args[1].value))
    if isinstance(node, ast.Attribute) and placement.receiver_class is not None and expr_own_kind(node.value, placement, declarations) == "direct":
        return declarations.members.get((id(placement.receiver_class), node.attr))
    return None

def record_aliases(placements: list[Placement], declarations: Declarations) -> None:
    for entry in placements:
        node = entry.node
        if not isinstance(node, ast.Assign) or entry.class_body is not None or (resolved := target_of(node.value, entry, declarations)) is None:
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
    targets_by_caller, seen, finished = neighbours_of(edges), set(), []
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
    callers_by_target, circles = neighbours_of([(target_id, caller_id) for caller_id, target_id in edges]), {}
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
    if direct_target is None or (spec := declarations.callable_params.get(id(direct_target))) is None:
        return nodes
    slots, keywords, drops_receiver = spec
    is_bound = drops_receiver and isinstance(call.func, ast.Attribute) and not (isinstance(call.func.value, ast.Name) and call.func.value.id in declarations.class_names)
    offset = 1 if is_bound else 0
    nodes.extend(call.args[slot - offset] for slot in slots if 0 <= slot - offset < len(call.args))
    nodes.extend(keyword.value for keyword in call.keywords if keyword.arg in keywords)
    return nodes

def resolved_calls(placements: list[Placement]) -> list[Call]:
    declarations, calls = declared_names(placements), []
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
    return [{"rule": "house(no-recursion)", "line": line, "message": message_of(caller.name, target.name)} for caller, target, line in calls if circles[id(caller)] == circles[id(target)]]

def bound_name_and_line_of(node: ast.AST) -> tuple[str | None, int]:
    if isinstance(node, (*NAMED_TYPES, *CAPTURE_TYPES)):
        return node.name, node.lineno
    if isinstance(node, ast.MatchMapping):
        return node.rest, node.lineno
    return (bound_name_of(node), node.lineno) if isinstance(node, (ast.alias, ast.Name)) else (None, 0)

def import_target_of(import_node: ast.Import | ast.ImportFrom | None, alias: ast.alias) -> tuple[object, ...] | None:
    if isinstance(import_node, ast.Import):
        return ("symbol", 0, alias.name.split(".")[0] if alias.asname is None else alias.name)
    if isinstance(import_node, ast.ImportFrom):
        return ("symbol", 0, f"{import_node.module}.{alias.name}") if import_node.level == 0 and import_node.module else ("from", import_node.level, import_node.module, alias.name)
    return None

def bindings_in(placements: list[Placement]) -> list[Binding]:
    bindings = []
    for entry in placements:
        node = entry.node
        if isinstance(node, ast.arg):
            bindings.append(Binding(entry.scopes, node.arg, node.lineno, True, None, entry.enclosing_loops, False, None))
            continue
        name, line = bound_name_and_line_of(node)
        if name is not None and entry.class_body is None:
            loop_id = id(node) if isinstance(node, ast.ExceptHandler) else entry.loop_target_id
            import_target = import_target_of(entry.import_node, node) if isinstance(node, ast.alias) else None
            bindings.append(Binding(entry.scopes, name, line, False, loop_id, entry.enclosing_loops, entry.is_comp_target, import_target))
    return sorted(bindings, key=lambda binding: binding.line)

def names_declared_elsewhere(placements: list[Placement], declaration: type[ast.Global] | type[ast.Nonlocal]) -> ScopedNames:
    return {(id(entry.scopes[0]), name) for entry in placements if isinstance(entry.node, declaration) for name in entry.node.names}

def owning_scopes(binding: Binding, nonlocal_names: ScopedNames, own_names: ScopedNames) -> tuple[Scope, ...]:
    if (id(binding.scopes[0]), binding.name) not in nonlocal_names:
        return binding.scopes
    owners = [index for index, scope in enumerate(binding.scopes) if (id(scope), binding.name) in own_names]
    return binding.scopes[owners[0]:] if owners else binding.scopes

def collect_scope_facts(placements: list[Placement], bindings: list[Binding], own_names: ScopedNames, nonlocal_names: ScopedNames) -> tuple[dict[tuple[int, str], set[int]], ScopedNames, ScopedNames, dict[tuple[int, str], set[tuple[object, ...] | None]]]:
    loop_ids: dict[tuple[int, str], set[int]] = {}
    non_loop_keys: ScopedNames = set()
    import_targets: dict[tuple[int, str], set[tuple[object, ...] | None]] = {}
    for binding in bindings:
        scope_key = (id(owning_scopes(binding, nonlocal_names, own_names)[0]), binding.name)
        import_targets.setdefault(scope_key, set()).add(binding.import_target)
        if binding.loop_id is not None:
            loop_ids.setdefault(scope_key, set()).add(binding.loop_id)
            continue
        non_loop_keys.add(scope_key)
    external_reads: ScopedNames = set()
    for entry in placements:
        node = entry.node
        if not (isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load)):
            continue
        owner_key = next(((id(scope), node.id) for scope in entry.scopes if (id(scope), node.id) in own_names), None)
        if owner_key is not None and owner_key not in non_loop_keys and owner_key not in external_reads and owner_key in loop_ids and not any(loop_id in loop_ids[owner_key] for loop_id in entry.enclosing_loops):
            external_reads.add(owner_key)
    return loop_ids, non_loop_keys, external_reads, import_targets

def shadows_outer_scope(binding: Binding, outer_key: tuple[int, str], facts: tuple[dict[tuple[int, str], set[int]], ScopedNames, ScopedNames, dict[tuple[int, str], set[tuple[object, ...] | None]]]) -> bool:
    loop_ids, non_loop_keys, external_reads, import_targets = facts
    if binding.import_target is not None and import_targets.get(outer_key) == {binding.import_target}:
        return False
    is_short_scope_binding = binding.is_comp_target or (binding.is_parameter and isinstance(binding.scopes[0], ast.Lambda))
    if is_short_scope_binding and outer_key not in non_loop_keys and outer_key not in external_reads:
        outer_loops = loop_ids.get(outer_key)
        if outer_loops and not any(loop_id in outer_loops for loop_id in binding.enclosing_loops):
            return False
    return True

def rebound_names(placements: list[Placement]) -> list[dict[str, object]]:
    global_names, nonlocal_names = names_declared_elsewhere(placements, ast.Global), names_declared_elsewhere(placements, ast.Nonlocal)
    bindings = [binding for binding in bindings_in(placements) if (id(binding.scopes[0]), binding.name) not in global_names]
    own_names = {(id(binding.scopes[0]), binding.name) for binding in bindings} - nonlocal_names
    parameters = {(id(binding.scopes[0]), binding.name) for binding in bindings if binding.is_parameter}
    facts, rows = collect_scope_facts(placements, bindings, own_names, nonlocal_names), {}
    for binding in bindings:
        scopes = owning_scopes(binding, nonlocal_names, own_names)
        key = (id(scopes[0]), binding.name)
        if not binding.is_parameter and key in parameters:
            rows.setdefault(("house(no-param-reassign)", *key), {"line": binding.line, "message": f"{binding.name} is a parameter; give the new value its own name"})
        is_shadowing = any((id(outer_scope), binding.name) in own_names and shadows_outer_scope(binding, (id(outer_scope), binding.name), facts) for outer_scope in scopes[1:])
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
        return [{**row, "path": file_path} for row in [*recursive_calls(placements), *rebound_names(placements), *nested_ternaries(placements)]]
    except (SyntaxError, ValueError, RecursionError, MemoryError) as unread:
        return [{"path": file_path, "unread": f"{file_path}: {unread}"}]

def main() -> None:
    json.dump([row for file_path in sys.argv[1:] for row in scanned_file(file_path)], sys.stdout)

main()
