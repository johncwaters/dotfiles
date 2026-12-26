use super::script_strings::decode_js_escapes;
pub use super::script_strings::unquote_script;
use super::{ResolvedCall, Target};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;
use std::rc::Rc;

pub const MAX_STEPS: usize = 24;
pub const MAX_WORK: usize = 48;
pub const MAX_EVAL_STRING_BYTES: usize = 256;
const MAX_RAW_STRING_BYTES: usize = MAX_EVAL_STRING_BYTES * 8;
pub const MAX_TOTAL_STRINGS_BYTES: usize = 32_768;
const GLOBAL_ROOTS: [&str; 4] = ["globalThis", "window", "self", "global"];
pub const FUNCTION_KINDS: [&str; 6] = ["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition"];
pub const CLASS_KINDS: [&str; 4] = ["class_declaration", "abstract_class_declaration", "class", "class_expression"];
const CALLBACK_METHODS: [&str; 14] = ["forEach", "map", "flatMap", "filter", "some", "every", "find", "findIndex", "reduce", "reduceRight", "then", "catch", "finally", "addEventListener"];
const CALLBACK_GLOBALS: [&str; 2] = ["queueMicrotask", "requestAnimationFrame"];

#[derive(Clone)]
pub enum ScriptBinding {
    Resolved(Target),
    Properties(Rc<HashMap<String, Target>>),
    ClassInstance(usize),
    GlobalRoot,
    Dynamic,
}

pub enum ResolveStep {
    Member(String),
    Promisify,
}

pub struct OpenScope {
    pub end: usize,
    pub names: Vec<String>,
    pub string_names: Vec<String>,
}

#[derive(Default)]
pub struct ScriptState {
    pub scopes: Vec<OpenScope>,
    pub bindings: HashMap<String, Vec<ScriptBinding>>,
    pub strings: HashMap<String, Vec<Option<String>>>,
    pub total_string_bytes: usize,
    pub owners: Vec<(Option<usize>, usize)>,
    pub classes_by_name: HashMap<String, usize>,
    pub callable_params: HashMap<usize, Vec<usize>>,
}

enum ObjectLookup<'tree> {
    Expression(Place<'tree>),
    Own(Target),
    Missing,
}

pub fn unwrap_transparent(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..MAX_STEPS {
        let is_wrapper = matches!(
            current.kind(),
            "parenthesized_expression" | "as_expression" | "satisfies_expression" | "non_null_expression" | "type_assertion" | "instantiation_expression" | "await_expression"
        );
        let Some(inner) = is_wrapper.then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

pub fn named_arguments(arguments: Place<'_>) -> Vec<Place<'_>> {
    arguments.children().filter(|child| child.is_named()).collect()
}

pub fn parameter_names_of(function: Place<'_>) -> Vec<String> {
    parameter_specs_of(function).into_iter().map(|(name, _, _)| name).collect()
}

fn find_type_query<'tree>(node: Place<'tree>) -> Option<Place<'tree>> {
    let mut pending = vec![node];
    for _ in 0..MAX_STEPS {
        let current = pending.pop()?;
        match current.kind() {
            "type_query" => return current.children().find(|part| part.is_named()),
            "parenthesized_type" | "union_type" => pending.extend(current.children().filter(|part| part.is_named())),
            _ => {}
        }
    }
    None
}

pub fn parameter_specs_of(function: Place<'_>) -> Vec<(String, Option<String>, bool)> {
    let Some(params) = function.field("parameters").or_else(|| function.field("parameter")) else {
        return Vec::new();
    };
    if params.kind() == "identifier" {
        return vec![(params.text().to_owned(), None, false)];
    }
    params
        .children()
        .filter(|child| child.is_named())
        .filter_map(|child| {
            let pattern = child.field("pattern").unwrap_or(child);
            if pattern.kind() != "identifier" {
                return None;
            }
            let type_node = child.field("type").and_then(|annotation| annotation.children().find(|part| part.is_named()));
            let typeof_target = type_node.and_then(find_type_query);
            let is_typeof = typeof_target.is_some();
            let type_name = typeof_target.or(type_node).map(|known| known.text().to_owned());
            Some((pattern.text().to_owned(), type_name, is_typeof))
        })
        .collect()
}

fn called_identifier_of(call: Place<'_>) -> Option<&str> {
    let callee = unwrap_transparent(call.field("function")?);
    if callee.kind() == "identifier" {
        return Some(callee.text());
    }
    let is_apply = callee.kind() == "member_expression" && callee.field("property").is_some_and(|prop| matches!(prop.text(), "call" | "apply"));
    let receiver = is_apply.then(|| callee.field("object").map(unwrap_transparent)).flatten()?;
    (receiver.kind() == "identifier").then(|| receiver.text())
}

fn record_called_parameter(call: Place<'_>, open_functions: &[(usize, usize, Vec<String>)], callable_params: &mut HashMap<usize, Vec<usize>>) {
    let Some(called_name) = called_identifier_of(call) else {
        return;
    };
    let Some((function_id, _, params)) = open_functions.iter().rev().find(|(_, _, names)| names.iter().any(|name| name == called_name)) else {
        return;
    };
    let Some(position) = params.iter().position(|name| name == called_name) else {
        return;
    };
    let slots = callable_params.entry(*function_id).or_default();
    if !slots.contains(&position) {
        slots.push(position);
    }
}

pub fn collect_structure(tree: &SyntaxTree) -> (HashMap<String, usize>, HashMap<usize, Vec<usize>>) {
    let mut classes_by_name = HashMap::new();
    let mut callable_params: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut open_functions: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for place in tree.places() {
        while open_functions.pop_if(|(_, end, _)| *end <= place.start()).is_some() {}
        if let Some(name) = CLASS_KINDS.contains(&place.kind()).then(|| place.field("name")).flatten() {
            classes_by_name.insert(name.text().to_owned(), place.id());
        }
        if place.is_named() && FUNCTION_KINDS.contains(&place.kind()) {
            open_functions.push((place.id(), place.range().end, parameter_names_of(place)));
        }
        if place.kind() == "call_expression" {
            record_called_parameter(place, &open_functions, &mut callable_params);
        }
    }
    (classes_by_name, callable_params)
}

fn queue_template_parts<'tree>(template: Place<'tree>, pending: &mut Vec<Place<'tree>>) -> Option<()> {
    let parts: Vec<Place> = template.children().filter(|child| matches!(child.kind(), "string_fragment" | "escape_sequence" | "template_substitution")).collect();
    for part in parts.into_iter().rev() {
        let piece = if part.kind() == "template_substitution" { part.children().find(|child| child.is_named())? } else { part };
        pending.push(piece);
    }
    Some(())
}

pub fn apply_step(value: ScriptBinding, step: ResolveStep) -> Option<ScriptBinding> {
    match step {
        ResolveStep::Promisify => match value {
            ScriptBinding::Resolved(target) if target.last_name() == Some("setTimeout") => {
                Some(ScriptBinding::Resolved(Target::Imported { module: "node:timers/promises".to_owned(), path: vec!["setTimeout".to_owned()] }))
            }
            _ => None,
        },
        ResolveStep::Member(member) => match value {
            ScriptBinding::GlobalRoot => Some(ScriptBinding::Resolved(Target::Global(vec![member]))),
            ScriptBinding::ClassInstance(owner_id) => Some(ScriptBinding::Resolved(Target::OwnMethod { owner_id, name: member })),
            ScriptBinding::Properties(properties) => properties.get(&member).cloned().map(ScriptBinding::Resolved),
            ScriptBinding::Resolved(target) => target.with_member(member).map(ScriptBinding::Resolved),
            ScriptBinding::Dynamic => None,
        },
    }
}

fn append_bounded_string(combined: &mut String, part: &str) -> Option<()> {
    if combined.len().saturating_add(part.len()) > MAX_EVAL_STRING_BYTES {
        return None;
    }
    combined.push_str(part);
    Some(())
}

impl ScriptState {
    pub fn eval_string(&self, expression: Place<'_>) -> Option<String> {
        let mut combined = String::new();
        let mut pending = vec![expression];
        for _ in 0..MAX_WORK {
            let Some(current) = pending.pop() else {
                return Some(combined);
            };
            let node = unwrap_transparent(current);
            match node.kind() {
                "string" if node.text().len() <= MAX_RAW_STRING_BYTES => append_bounded_string(&mut combined, &unquote_script(node.text())?)?,
                "string_fragment" | "escape_sequence" if node.text().len() <= MAX_RAW_STRING_BYTES => {
                    let raw = node.text();
                    let decoded = raw.contains('\\').then(|| decode_js_escapes(raw));
                    append_bounded_string(&mut combined, decoded.as_deref().unwrap_or(raw))?;
                }
                "identifier" => append_bounded_string(&mut combined, self.strings.get(node.text())?.last()?.as_deref()?)?,
                "binary_expression" if node.operator() == Some("+") => {
                    pending.push(node.field("right")?);
                    pending.push(node.field("left")?);
                }
                "template_string" => queue_template_parts(node, &mut pending)?,
                _ => return None,
            }
        }
        None
    }

    pub fn property_key(&self, key_place: Option<Place<'_>>) -> Option<String> {
        let key = key_place?;
        match key.kind() {
            "property_identifier" | "private_property_identifier" | "identifier" => Some(key.text().to_owned()),
            "string" => unquote_script(key.text()),
            "computed_property_name" => self.eval_string(key.children().find(|child| child.is_named())?),
            _ => None,
        }
    }

    fn require_module(&self, call: Place<'_>) -> Option<String> {
        let callee = unwrap_transparent(call.field("function")?);
        let is_loader = (callee.kind() == "identifier" && callee.text() == "require") || callee.kind() == "import";
        is_loader.then(|| self.eval_string(*named_arguments(call.field("arguments")?).first()?)).flatten()
    }

    fn promisify_argument<'tree>(&self, call: Place<'tree>) -> Option<Place<'tree>> {
        let callee = unwrap_transparent(call.field("function")?);
        let is_promisify = callee.field("property").unwrap_or(callee).text() == "promisify";
        is_promisify.then(|| named_arguments(call.field("arguments")?).first().copied()).flatten()
    }

    fn reflect_get<'tree>(&self, call: Place<'tree>) -> Option<(Place<'tree>, String)> {
        let callee = unwrap_transparent(call.field("function")?);
        let is_reflect_get = callee.kind() == "member_expression"
            && callee.field("object").map(unwrap_transparent).is_some_and(|node| node.text() == "Reflect")
            && callee.field("property").is_some_and(|prop| prop.text() == "get");
        let args = is_reflect_get.then(|| call.field("arguments").map(named_arguments)).flatten()?;
        Some((*args.first()?, self.eval_string(*args.get(1)?)?))
    }

    fn object_assign_source<'tree>(&self, call: Place<'tree>) -> Option<Place<'tree>> {
        let callee = unwrap_transparent(call.field("function")?);
        let is_assign = callee.kind() == "member_expression"
            && callee.field("object").map(unwrap_transparent).is_some_and(|node| node.text() == "Object")
            && callee.field("property").is_some_and(|prop| prop.text() == "assign");
        let args = is_assign.then(|| call.field("arguments").map(named_arguments)).flatten()?;
        if args.len() < 2 {
            return None;
        }
        let is_plain_object = |node: Place<'_>| {
            let inner = unwrap_transparent(node);
            inner.kind() == "object" && !inner.children().any(|child| child.kind() == "spread_element")
        };
        args[1..].iter().copied().rev().find(|arg| !is_plain_object(*arg)).or_else(|| args.last().copied())
    }

    fn step_back_call<'tree>(&self, call: Place<'tree>, steps: &mut Vec<ResolveStep>) -> Option<Place<'tree>> {
        if let Some(inner) = self.promisify_argument(call) {
            steps.push(ResolveStep::Promisify);
            return Some(inner);
        }
        if let Some((receiver, key)) = self.reflect_get(call) {
            steps.push(ResolveStep::Member(key));
            return Some(receiver);
        }
        if let Some(source) = self.object_assign_source(call) {
            return Some(source);
        }
        let callee = unwrap_transparent(call.field("function")?);
        (callee.kind() == "member_expression" && callee.field("property").is_some_and(|prop| prop.text() == "bind")).then(|| callee.field("object")).flatten()
    }

    fn step_back<'tree>(&self, current: Place<'tree>, steps: &mut Vec<ResolveStep>) -> Option<Place<'tree>> {
        match current.kind() {
            "member_expression" => {
                steps.push(ResolveStep::Member(current.field("property")?.text().to_owned()));
                current.field("object")
            }
            "subscript_expression" => {
                steps.push(ResolveStep::Member(self.eval_string(current.field("index")?)?));
                current.field("object")
            }
            "call_expression" => self.step_back_call(current, steps),
            _ => None,
        }
    }

    pub fn resolve_typeof_binding(&self, name: &str) -> ScriptBinding {
        self.resolve_identifier(name).unwrap_or(ScriptBinding::Dynamic)
    }

    fn resolve_identifier(&self, name: &str) -> Option<ScriptBinding> {
        if let Some(known) = self.bindings.get(name).and_then(|stack| stack.last()) {
            return (!matches!(known, ScriptBinding::Dynamic)).then(|| known.clone());
        }
        if GLOBAL_ROOTS.contains(&name) {
            return Some(ScriptBinding::GlobalRoot);
        }
        Some(ScriptBinding::Resolved(Target::Global(vec![name.to_owned()])))
    }

    fn resolve_base(&self, node: Place<'_>) -> Option<ScriptBinding> {
        match node.kind() {
            "this" => self.owners.last().and_then(|(owner_id, _)| *owner_id).map(ScriptBinding::ClassInstance).or(Some(ScriptBinding::GlobalRoot)),
            "new_expression" => self.classes_by_name.get(unwrap_transparent(node.field("constructor")?).text()).map(|class_id| ScriptBinding::ClassInstance(*class_id)),
            "call_expression" => self.require_module(node).map(|module| ScriptBinding::Resolved(Target::Imported { module, path: Vec::new() })),
            "identifier" => self.resolve_identifier(node.text()),
            _ => None,
        }
    }

    fn object_member_place<'tree>(&self, object: Place<'tree>, member: &str) -> Option<Place<'tree>> {
        object.children().find_map(|child| match child.kind() {
            "shorthand_property_identifier" if child.text() == member => Some(child),
            "pair" if self.property_key(child.field("key")).as_deref() == Some(member) => child.field("value"),
            _ => None,
        })
    }

    pub fn object_spread_binding(&self, object: Place<'_>) -> Option<ScriptBinding> {
        let spreads: Vec<Place<'_>> = object.children().filter(|child| child.kind() == "spread_element").filter_map(|spread| spread.children().find(|part| part.is_named())).collect();
        spreads.into_iter().rev().find_map(|expr| self.resolve_binding(expr).filter(|binding| matches!(binding, ScriptBinding::Resolved(_) | ScriptBinding::GlobalRoot | ScriptBinding::Properties(_))))
    }

    fn step_into_object<'tree>(&self, object: Place<'tree>, steps: &mut Vec<ResolveStep>) -> ObjectLookup<'tree> {
        let Some(ResolveStep::Member(member)) = steps.pop() else {
            return ObjectLookup::Missing;
        };
        let Some(value) = self.object_member_place(object, &member) else {
            let spread_expr = object.children().filter(|child| child.kind() == "spread_element").filter_map(|spread| spread.children().find(|part| part.is_named())).last();
            if let Some(spread_expr) = spread_expr {
                steps.push(ResolveStep::Member(member));
                return ObjectLookup::Expression(spread_expr);
            }
            return ObjectLookup::Own(Target::OwnMethod { owner_id: object.id(), name: member });
        };
        if FUNCTION_KINDS.contains(&unwrap_transparent(value).kind()) {
            return ObjectLookup::Own(Target::OwnMethod { owner_id: object.id(), name: member });
        }
        ObjectLookup::Expression(value)
    }

    pub fn resolve_binding(&self, expression: Place<'_>) -> Option<ScriptBinding> {
        let mut current = unwrap_transparent(expression);
        let mut steps = Vec::new();
        for _ in 0..MAX_STEPS {
            if current.kind() == "object" {
                match self.step_into_object(current, &mut steps) {
                    ObjectLookup::Expression(next) => current = unwrap_transparent(next),
                    ObjectLookup::Own(target) => return Some(ScriptBinding::Resolved(target)),
                    ObjectLookup::Missing => return None,
                }
                continue;
            }
            let Some(next) = self.step_back(current, &mut steps) else {
                break;
            };
            current = unwrap_transparent(next);
        }
        let mut value = self.resolve_base(current)?;
        for step in steps.into_iter().rev() {
            value = apply_step(value, step)?;
        }
        Some(value)
    }

    pub fn resolve_target(&self, expression: Place<'_>) -> Option<Target> {
        match self.resolve_binding(expression)? {
            ScriptBinding::Resolved(target) => Some(target),
            _ => None,
        }
    }

    pub fn object_properties(&self, object: Place<'_>) -> HashMap<String, Target> {
        let mut properties = HashMap::new();
        for child in object.children().filter(|child| child.is_named()) {
            if let Some((key, target)) = self.object_entry(object.id(), child) {
                properties.insert(key, target);
            }
        }
        properties
    }

    fn object_entry(&self, owner_id: usize, child: Place<'_>) -> Option<(String, Target)> {
        match child.kind() {
            "method_definition" => {
                let key = self.property_key(child.field("name"))?;
                Some((key.clone(), Target::OwnMethod { owner_id, name: key }))
            }
            "shorthand_property_identifier" => Some((child.text().to_owned(), self.resolve_target(child)?)),
            "pair" => {
                let key = self.property_key(child.field("key"))?;
                let inner = unwrap_transparent(child.field("value")?);
                let target = if FUNCTION_KINDS.contains(&inner.kind()) { Target::OwnMethod { owner_id, name: key.clone() } } else { self.resolve_target(inner)? };
                Some((key, target))
            }
            _ => None,
        }
    }

    pub fn resolve_direct_call<'tree>(&self, call: Place<'tree>) -> Option<ResolvedCall<'tree>> {
        let callee = unwrap_transparent(call.field("function")?);
        let arguments = call.field("arguments");
        if let Some((target, skips_first)) = self.indirect_invocation(callee, arguments) {
            return Some(ResolvedCall { call_start: call.start(), call, target, arguments, is_callback: false, skips_first_argument: skips_first, preset_keywords: Vec::new() });
        }
        let target = self.resolve_target(callee)?;
        Some(ResolvedCall { call_start: call.start(), call, target, arguments, is_callback: false, skips_first_argument: false, preset_keywords: Vec::new() })
    }

    fn indirect_invocation(&self, callee: Place<'_>, arguments: Option<Place<'_>>) -> Option<(Target, bool)> {
        if callee.kind() != "member_expression" {
            return None;
        }
        let property = callee.field("property")?.text();
        let receiver = unwrap_transparent(callee.field("object")?);
        if matches!(property, "call" | "apply") {
            return Some((self.resolve_target(receiver)?, true));
        }
        (receiver.text() == "Reflect" && property == "apply").then(|| self.resolve_target(*named_arguments(arguments?).first()?).map(|target| (target, false))).flatten()
    }

    pub fn resolve_callbacks<'tree>(&self, call: Place<'tree>, direct_target: Option<&Target>, calls: &mut Vec<ResolvedCall<'tree>>) {
        let (Some(arguments), Some(callee)) = (call.field("arguments"), call.field("function").map(unwrap_transparent)) else {
            return;
        };
        let passed = named_arguments(arguments);
        for slot in self.callback_slots(callee, direct_target) {
            if let Some((argument, target)) = passed.get(slot).copied().and_then(|node| Some((node, self.resolve_target(node)?))) {
                calls.push(ResolvedCall { call_start: argument.start(), call, target, arguments: None, is_callback: true, skips_first_argument: false, preset_keywords: Vec::new() });
            }
        }
        self.resolve_array_callbacks(callee, call, calls);
    }

    fn callback_slots(&self, callee: Place<'_>, direct_target: Option<&Target>) -> Vec<usize> {
        if let Some(Target::LocalFunction { id, .. }) = direct_target
            && let Some(slots) = self.callable_params.get(id)
        {
            return slots.clone();
        }
        if callee.kind() == "identifier" && CALLBACK_GLOBALS.contains(&callee.text()) {
            return vec![0];
        }
        if callee.kind() == "member_expression" {
            let property = callee.field("property").map(Place::text).unwrap_or_default();
            if property == "addEventListener" {
                return vec![1];
            }
            if CALLBACK_METHODS.contains(&property) {
                return vec![0];
            }
        }
        Vec::new()
    }

    fn resolve_array_callbacks<'tree>(&self, callee: Place<'tree>, call: Place<'tree>, calls: &mut Vec<ResolvedCall<'tree>>) {
        let is_each = callee.kind() == "member_expression" && callee.field("property").is_some_and(|prop| matches!(prop.text(), "forEach" | "map"));
        let Some(receiver) = is_each.then(|| callee.field("object").map(unwrap_transparent)).flatten().filter(|node| node.kind() == "array") else {
            return;
        };
        for element in named_arguments(receiver) {
            if let Some(target) = self.resolve_target(element) {
                calls.push(ResolvedCall { call_start: element.start(), call, target, arguments: None, is_callback: true, skips_first_argument: false, preset_keywords: Vec::new() });
            }
        }
    }
}
