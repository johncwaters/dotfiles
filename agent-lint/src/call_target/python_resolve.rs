use super::{ResolvedCall, Target};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

pub const MAX_STEPS: usize = 24;
pub const MAX_WORK: usize = 48;
pub const MAX_EVAL_STRING_BYTES: usize = 256;
pub const MAX_TOTAL_STRINGS_BYTES: usize = 32_768;
const CALLBACK_BUILTINS: [&str; 2] = ["map", "filter"];
const CALLBACK_METHODS: [&str; 4] = ["submit", "map", "to_thread", "apply_async"];
const FORWARDING_CALLBACK_CALLS: [&str; 4] = ["to_thread", "submit", "apply_async", "run_sync"];

pub struct PythonStructure {
    pub classes_by_name: HashMap<String, usize>,
    pub callable_params: HashMap<usize, Vec<usize>>,
    pub async_ranges: Vec<Range<usize>>,
}

#[derive(Clone)]
pub enum PythonBinding {
    Resolved(Target),
    Partial { target: Target, preset_keywords: Vec<String> },
    Properties(Rc<HashMap<String, Target>>),
    ClassInstance(usize),
    Dynamic,
}

pub enum PythonStep {
    Member(String),
    Partial(Vec<String>),
}

pub struct OpenScope {
    pub end: usize,
    pub names: Vec<String>,
    pub string_names: Vec<String>,
    pub dict_key_names: Vec<String>,
    pub static_import_names: Vec<String>,
}

#[derive(Default)]
pub struct PythonState {
    pub scopes: Vec<OpenScope>,
    pub bindings: HashMap<String, Vec<PythonBinding>>,
    pub strings: HashMap<String, Vec<Option<String>>>,
    pub total_string_bytes: usize,
    pub dict_keys: HashMap<String, Vec<Option<HashSet<String>>>>,
    pub static_imports: HashMap<String, Vec<bool>>,
    pub self_attrs: HashMap<(usize, String), PythonBinding>,
    pub classes: Vec<(usize, usize)>,
    pub classes_by_name: HashMap<String, usize>,
    pub callable_params: HashMap<usize, Vec<usize>>,
}

pub fn unquote_python(text: &str) -> Option<String> {
    let stripped = text.trim_start_matches(['r', 'R', 'u', 'U', 'b', 'B']);
    for delimiter in ["\"\"\"", "'''", "\"", "'"] {
        if stripped.len() >= delimiter.len() * 2 && stripped.starts_with(delimiter) && stripped.ends_with(delimiter) {
            return Some(stripped[delimiter.len()..stripped.len() - delimiter.len()].to_owned());
        }
    }
    None
}

pub fn unwrap_python(place: Place<'_>) -> Place<'_> {
    let mut current = place;
    for _ in 0..MAX_STEPS {
        let Some(inner) = (current.kind() == "parenthesized_expression").then(|| current.children().find(|child| child.is_named())).flatten() else {
            break;
        };
        current = inner;
    }
    current
}

pub fn parameter_names_of<'tree>(function: Place<'tree>) -> Vec<String> {
    let Some(params) = function.field("parameters") else {
        return Vec::new();
    };
    let name_of = |child: Place<'tree>| match child.kind() {
        "identifier" => Some(child),
        "default_parameter" | "typed_default_parameter" => child.field("name"),
        "typed_parameter" | "list_splat_pattern" | "dictionary_splat_pattern" => child.children().find(|part| part.kind() == "identifier"),
        _ => None,
    };
    params.children().filter(|child| child.is_named()).filter_map(name_of).map(|known| known.text().to_owned()).collect()
}

fn record_called_parameter(call: Place<'_>, open_functions: &[(usize, usize, Vec<String>)], callable_params: &mut HashMap<usize, Vec<usize>>) {
    let Some(callee) = call.field("function").map(unwrap_python).filter(|node| node.kind() == "identifier") else {
        return;
    };
    let called_name = callee.text();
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

pub fn collect_structure(tree: &SyntaxTree) -> PythonStructure {
    let mut classes_by_name = HashMap::new();
    let mut callable_params: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut async_ranges = Vec::new();
    let mut open_functions: Vec<(usize, usize, Vec<String>)> = Vec::new();
    for place in tree.places() {
        while open_functions.pop_if(|(_, end, _)| *end <= place.start()).is_some() {}
        if let Some(name) = (place.kind() == "class_definition").then(|| place.field("name")).flatten() {
            classes_by_name.insert(name.text().to_owned(), place.id());
        }
        if place.kind() == "function_definition" {
            if place.children().any(|child| child.kind() == "async") {
                async_ranges.push(place.range());
            }
            open_functions.push((place.id(), place.range().end, parameter_names_of(place)));
        }
        if place.kind() == "call" {
            record_called_parameter(place, &open_functions, &mut callable_params);
        }
    }
    PythonStructure { classes_by_name, callable_params, async_ranges }
}

pub fn positional_arguments(arguments: Place<'_>) -> Vec<Place<'_>> {
    arguments.children().filter(|child| child.is_named() && child.kind() != "keyword_argument").collect()
}

pub fn keyword_names_in(arguments: Place<'_>) -> Vec<String> {
    arguments.children().filter(|child| child.kind() == "keyword_argument").filter_map(|kw| kw.field("name").map(|name| name.text().to_owned())).collect()
}

pub fn dict_literal_keys(expression: Place<'_>) -> Option<HashSet<String>> {
    let node = unwrap_python(expression);
    if node.kind() == "dictionary" {
        let keys = node.children().filter(|child| child.kind() == "pair").filter_map(|pair| pair.field("key").and_then(|found| unquote_python(found.text()))).collect();
        return Some(keys);
    }
    let is_dict_call = node.kind() == "call" && node.field("function").is_some_and(|callee| callee.text() == "dict");
    is_dict_call.then(|| node.field("arguments").map(keyword_names_in).unwrap_or_default().into_iter().collect())
}

fn append_bounded_string(combined: &mut String, part: &str) -> Option<()> {
    if combined.len().saturating_add(part.len()) > MAX_EVAL_STRING_BYTES {
        return None;
    }
    combined.push_str(part);
    Some(())
}

fn apply_python_step(value: PythonBinding, step: PythonStep, self_attrs: &HashMap<(usize, String), PythonBinding>) -> Option<PythonBinding> {
    match step {
        PythonStep::Partial(keywords) => match value {
            PythonBinding::Resolved(target) => Some(PythonBinding::Partial { target, preset_keywords: keywords }),
            PythonBinding::Partial { target, mut preset_keywords } => {
                preset_keywords.extend(keywords);
                Some(PythonBinding::Partial { target, preset_keywords })
            }
            _ => None,
        },
        PythonStep::Member(member) => match value {
            PythonBinding::ClassInstance(owner_id) => {
                if let Some(bound) = self_attrs.get(&(owner_id, member.clone())) {
                    return (!matches!(bound, PythonBinding::Dynamic)).then(|| bound.clone());
                }
                Some(PythonBinding::Resolved(Target::OwnMethod { owner_id, name: member }))
            }
            PythonBinding::Properties(properties) => properties.get(&member).cloned().map(PythonBinding::Resolved),
            PythonBinding::Resolved(target) => target.with_member(member).map(PythonBinding::Resolved),
            _ => None,
        },
    }
}

impl PythonState {
    pub fn eval_string(&self, expression: Place<'_>) -> Option<String> {
        let mut combined = String::new();
        let mut pending = vec![expression];
        for _ in 0..MAX_WORK {
            let Some(current) = pending.pop() else {
                return Some(combined);
            };
            let node = unwrap_python(current);
            match node.kind() {
                "string" => append_bounded_string(&mut combined, &unquote_python(node.text())?)?,
                "identifier" => append_bounded_string(&mut combined, self.strings.get(node.text())?.last()?.as_deref()?)?,
                "concatenated_string" => {
                    let parts: Vec<Place> = node.children().filter(|child| child.is_named()).collect();
                    pending.extend(parts.into_iter().rev());
                }
                "binary_operator" if node.operator() == Some("+") => {
                    pending.push(node.field("right")?);
                    pending.push(node.field("left")?);
                }
                _ => return None,
            }
        }
        None
    }

    fn import_module_call(&self, call: Place<'_>) -> Option<String> {
        let callee = unwrap_python(call.field("function")?);
        let is_dynamic = matches!(callee.text(), "__import__" | "import_module" | "importlib.import_module");
        is_dynamic.then(|| self.eval_string(*positional_arguments(call.field("arguments")?).first()?)).flatten()
    }

    fn step_back<'tree>(&self, current: Place<'tree>, steps: &mut Vec<PythonStep>) -> Option<Place<'tree>> {
        match current.kind() {
            "attribute" => {
                let member = current.field("attribute")?.text();
                if !matches!(member, "__call__" | "__dict__") {
                    steps.push(PythonStep::Member(member.to_owned()));
                }
                current.field("object")
            }
            "subscript" => {
                steps.push(PythonStep::Member(self.eval_string(current.field("subscript")?)?));
                current.field("value")
            }
            "call" => self.step_back_call(current, steps),
            _ => None,
        }
    }

    fn step_back_attrgetter<'tree>(&self, callee: Place<'tree>, args: &[Place<'tree>], steps: &mut Vec<PythonStep>) -> Option<Place<'tree>> {
        let inner = (callee.kind() == "call" && args.len() == 1).then(|| callee.field("function").map(unwrap_python)).flatten()?;
        if inner.field("attribute").unwrap_or(inner).text() != "attrgetter" {
            return None;
        }
        let attr = self.eval_string(*positional_arguments(callee.field("arguments")?).first()?)?;
        steps.extend(attr.split('.').rev().map(|part| PythonStep::Member(part.to_owned())));
        Some(args[0])
    }

    fn step_back_call<'tree>(&self, call: Place<'tree>, steps: &mut Vec<PythonStep>) -> Option<Place<'tree>> {
        let callee = unwrap_python(call.field("function")?);
        let args = positional_arguments(call.field("arguments")?);
        let callee_name = callee.field("attribute").unwrap_or(callee).text();
        if callee_name == "getattr" && args.len() >= 2 {
            steps.push(PythonStep::Member(self.eval_string(args[1])?));
            return Some(args[0]);
        }
        if callee_name == "vars" && args.len() == 1 {
            return Some(args[0]);
        }
        if callee_name == "partial" && !args.is_empty() {
            steps.push(PythonStep::Partial(keyword_names_in(call.field("arguments")?)));
            return Some(args[0]);
        }
        self.step_back_attrgetter(callee, &args, steps)
    }

    fn resolve_identifier(&self, name: &str) -> Option<PythonBinding> {
        if matches!(name, "self" | "cls") {
            return self.classes.last().map(|(class_id, _)| PythonBinding::ClassInstance(*class_id));
        }
        if let Some(known) = self.bindings.get(name).and_then(|stack| stack.last()) {
            return (!matches!(known, PythonBinding::Dynamic)).then(|| known.clone());
        }
        Some(PythonBinding::Resolved(Target::Global(vec![name.to_owned()])))
    }

    fn resolve_base(&self, node: Place<'_>) -> Option<PythonBinding> {
        match node.kind() {
            "identifier" => self.resolve_identifier(node.text()),
            "call" => {
                if let Some(module) = self.import_module_call(node) {
                    return Some(PythonBinding::Resolved(Target::Imported { module, path: Vec::new() }));
                }
                let callee = unwrap_python(node.field("function")?);
                self.classes_by_name.get(callee.text()).map(|class_id| PythonBinding::ClassInstance(*class_id))
            }
            _ => None,
        }
    }

    fn step_into_dictionary<'tree>(&self, dictionary: Place<'tree>, steps: &mut Vec<PythonStep>) -> Option<Place<'tree>> {
        let PythonStep::Member(member) = steps.pop()? else {
            return None;
        };
        dictionary
            .children()
            .filter(|child| child.kind() == "pair")
            .find(|pair| pair.field("key").and_then(|found| self.eval_string(found)).as_deref() == Some(member.as_str()))
            .and_then(|pair| pair.field("value"))
    }

    pub fn resolve_binding(&self, expression: Place<'_>) -> Option<PythonBinding> {
        let mut current = unwrap_python(expression);
        let mut steps = Vec::new();
        for _ in 0..MAX_STEPS {
            if current.kind() == "dictionary" {
                current = unwrap_python(self.step_into_dictionary(current, &mut steps)?);
                continue;
            }
            let Some(next) = self.step_back(current, &mut steps) else {
                break;
            };
            current = unwrap_python(next);
        }
        let mut value = self.resolve_base(current)?;
        for step in steps.into_iter().rev() {
            value = apply_python_step(value, step, &self.self_attrs)?;
        }
        Some(value)
    }

    pub fn resolve_target_and_keywords(&self, expression: Place<'_>) -> Option<(Target, Vec<String>)> {
        match self.resolve_binding(expression)? {
            PythonBinding::Resolved(target) => Some((target, Vec::new())),
            PythonBinding::Partial { target, preset_keywords } => Some((target, preset_keywords)),
            _ => None,
        }
    }

    pub fn dictionary_properties(&self, dictionary: Place<'_>) -> HashMap<String, Target> {
        let mut properties = HashMap::new();
        for pair in dictionary.children().filter(|child| child.kind() == "pair") {
            let entry = pair.field("key").and_then(|found| self.eval_string(found)).zip(pair.field("value").and_then(|expr| self.resolve_target_and_keywords(expr)));
            if let Some((key, (target, _))) = entry {
                properties.insert(key, target);
            }
        }
        properties
    }

    pub fn resolve_callbacks<'tree>(&self, call: Place<'tree>, direct_target: Option<&Target>, calls: &mut Vec<ResolvedCall<'tree>>) {
        let (Some(arguments), Some(callee)) = (call.field("arguments"), call.field("function").map(unwrap_python)) else {
            return;
        };
        let passed = positional_arguments(arguments);
        let callee_name = callee.field("attribute").unwrap_or(callee).text();
        let forwards_kwargs = FORWARDING_CALLBACK_CALLS.contains(&callee_name) || direct_target.and_then(Target::last_name).is_some_and(|name| FORWARDING_CALLBACK_CALLS.contains(&name));
        let forwarded_args = forwards_kwargs.then_some(arguments);
        for slot in self.callback_slots(callee, direct_target) {
            if let Some((target, preset_keywords)) = passed.get(slot).and_then(|expr| self.resolve_target_and_keywords(*expr)) {
                calls.push(ResolvedCall { call_start: passed[slot].start(), call, target, arguments: forwarded_args, is_callback: true, skips_first_argument: false, preset_keywords });
            }
        }
        for keyword in arguments.children().filter(|child| child.kind() == "keyword_argument" && child.field("name").is_some_and(|name| name.text() == "target")) {
            if let Some((target, preset_keywords)) = keyword.field("value").and_then(|expr| self.resolve_target_and_keywords(expr)) {
                calls.push(ResolvedCall { call_start: keyword.start(), call, target, arguments: Some(arguments), is_callback: true, skips_first_argument: false, preset_keywords });
            }
        }
    }

    fn callback_slots(&self, callee: Place<'_>, direct_target: Option<&Target>) -> Vec<usize> {
        if let Some(Target::LocalFunction { id, .. }) = direct_target
            && let Some(slots) = self.callable_params.get(id)
        {
            return slots.clone();
        }
        let callee_name = callee.field("attribute").unwrap_or(callee).text();
        if callee_name == "run_in_executor" || direct_target.and_then(Target::last_name) == Some("run_in_executor") {
            return vec![1];
        }
        let is_anyio_run_sync = matches!(direct_target, Some(Target::Imported { module, path }) if path.last().map(String::as_str) == Some("run_sync") && (module == "anyio.to_thread" || (module == "anyio" && path.iter().any(|segment| segment == "to_thread"))))
            || (callee_name == "run_sync" && callee.field("object").is_some_and(|owner| owner.text().ends_with("to_thread")));
        if is_anyio_run_sync {
            return vec![0];
        }
        if CALLBACK_BUILTINS.contains(&callee_name) || CALLBACK_METHODS.contains(&callee_name) || direct_target.and_then(Target::last_name).is_some_and(|name| CALLBACK_METHODS.contains(&name)) {
            return vec![0];
        }
        Vec::new()
    }
}
