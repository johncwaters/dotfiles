use super::binding::{Binding, Holds};
use super::number::is_zero_literal;
use super::words;
use crate::pattern::Pattern;
use crate::source::dart::{DartCode, just_before};
use crate::source::masked::MaskedText;
use crate::text::floor_boundary;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

const WORDS_THAT_ARE_NO_TYPE: [&str; 42] = [
    "return",
    "await",
    "throw",
    "new",
    "in",
    "is",
    "as",
    "case",
    "else",
    "yield",
    "import",
    "export",
    "part",
    "library",
    "extends",
    "implements",
    "with",
    "on",
    "show",
    "hide",
    "get",
    "set",
    "final",
    "var",
    "const",
    "late",
    "required",
    "static",
    "enum",
    "class",
    "mixin",
    "extension",
    "typedef",
    "void",
    "operator",
    "covariant",
    "external",
    "abstract",
    "factory",
    "default",
    "do",
    "assert",
];
static TYPED: Pattern = Pattern::new(r"(?<![\w$.])(?:(?:late|final|const|required|covariant|static)\s+)*([A-Za-z_$][\w$.]*(?:<[^;(){}=]{0,200}>)?)\??\s+([a-z_$][\w$]*)\s*(?=[=;,)}\]]|\bin\b)");
static KEYWORD: Pattern = Pattern::new(r"\b(final|var|const)\s+([a-z_$][\w$]*)\s*(?=[=;]|\bin\b)");
static CAUGHT: Pattern = Pattern::new(r"\b(catch)\s*\(\s*(\w+)");
static LOOP_COUNTER: Pattern = Pattern::new(r"\bfor\s*\(\s*(var|int)\s+([ij])\s*=");
static CALLBACK_TYPE: Pattern = Pattern::new(r"\bFunction\s{0,80}(?:<[^()]{0,200}>\s{0,80})?\(");
static BARE_NAME: Pattern = Pattern::new(r"^\w+$");

struct Named<'code> {
    index: usize,
    match_start: usize,
    type_name: &'code str,
    name: &'code str,
}

fn named_by<'code>(pattern: &Pattern, code: &'code str) -> Vec<Named<'code>> {
    let is_dictated = |start: usize| just_before(code, start).trim_end().ends_with("@override");
    let found = pattern.captures_in(code).into_iter().filter(|written| !is_dictated(written.range.start));
    let named = found.filter_map(|binding| {
        let (type_name, name) = (binding.group(1), binding.group(2));
        let index = binding.range.start + code[binding.range.clone()].rfind(name)?;
        Some(Named { index, match_start: binding.range.start, type_name, name })
    });
    named.collect()
}

const MAX_DART_ZERO_WINDOW_BYTES: usize = 128;

fn is_constant_zero(code: &str, named: &Named<'_>) -> bool {
    let header = &code[named.match_start..named.index];
    let is_const = matches!(named.type_name, "const" | "final") || header.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').any(|word| matches!(word, "const" | "final"));
    if !is_const {
        return false;
    }
    let after_name = code[named.index + named.name.len()..].trim_start();
    let Some(rhs) = after_name.strip_prefix('=').filter(|rest| !rest.starts_with('=')) else {
        return false;
    };
    let window = &rhs[..floor_boundary(rhs, MAX_DART_ZERO_WINDOW_BYTES)];
    let Some(end) = window.find([';', ',', ')']) else {
        return false;
    };
    is_zero_literal(&window[..end])
}

fn held_by(code: &str, named: &Named<'_>) -> Holds {
    if is_constant_zero(code, named) {
        return Holds::Anything;
    }
    match named.type_name {
        "bool" => Holds::Truth,
        "int" | "double" | "num" => Holds::Number,
        _ => Holds::Anything,
    }
}

fn closure_parameters<'code>(dart: &DartCode<'code>) -> Vec<Named<'code>> {
    let parameters = dart.functions.iter().filter(|function| function.name.is_empty()).flat_map(|function| function.parameters.iter().cloned());
    let named = parameters.map(|range| {
        let name = dart.code[range.clone()].trim();
        let index = range.end - dart.code[range].trim_start().len();
        Named { index, match_start: index, type_name: "", name }
    });
    named.filter(|parameter| BARE_NAME.matches(parameter.name)).collect()
}

fn dictated_ranges(dart: &DartCode) -> Vec<Range<usize>> {
    let openings = CALLBACK_TYPE.ranges_in(dart.code).into_iter().map(|found| found.end - 1);
    let callbacks = openings.map(|open_index| open_index..dart.brackets.partner_of(open_index).unwrap_or(open_index));
    let mut ranges: Vec<Range<usize>> = callbacks.chain(dart.overridden_parameters()).collect();
    ranges.sort_by_key(|range| range.start);
    ranges
}

fn enclosing_brace_starts(code: &str) -> Vec<usize> {
    let mut open = vec![0_usize];
    let mut owners = Vec::with_capacity(code.len());
    for (index, byte) in code.bytes().enumerate() {
        owners.push(*open.last().unwrap_or(&0));
        if byte == b'{' {
            open.push(index + 1);
        }
        if byte == b'}' && open.len() > 1 {
            open.pop();
        }
    }
    owners
}

struct DartFunctionSpan<'code> {
    open_index: usize,
    header_end: usize,
    name: &'code str,
}

fn sorted_function_spans<'code>(dart: &DartCode<'code>) -> Vec<DartFunctionSpan<'code>> {
    let mut spans: Vec<DartFunctionSpan<'code>> =
        dart.functions.iter().map(|function| DartFunctionSpan { open_index: function.open_index, header_end: function.header_end, name: function.name }).collect();
    spans.sort_by_key(|span| span.open_index);
    spans
}

fn enclosing_function_index(index: usize, functions: &[DartFunctionSpan<'_>]) -> Option<usize> {
    let position = functions.partition_point(|span| span.open_index < index);
    let candidate = position.checked_sub(1)?;
    (index < functions[candidate].header_end).then_some(candidate)
}

fn coordinate_scope_of(index: usize, functions: &[DartFunctionSpan<'_>], brace_owners: &[usize]) -> (bool, usize) {
    if let Some(function_index) = enclosing_function_index(index, functions) {
        return (true, functions[function_index].open_index);
    }
    (false, brace_owners.get(index).copied().unwrap_or(0))
}

fn is_data_bool_in_dart(index: usize, binding: &Binding<'_>, code: &str, functions: &[DartFunctionSpan<'_>], bool_counts: &[usize]) -> bool {
    if binding.holds != Holds::Truth {
        return false;
    }
    let after = code[index + binding.name.len()..].trim_start();
    if after.starts_with('=') && !after.starts_with("==") {
        return false;
    }
    let Some(function_index) = enclosing_function_index(index, functions) else {
        return false;
    };
    let function = &functions[function_index];
    !function.name.is_empty() && words::is_bool_data_parameter(function.name, binding.name, bool_counts[function_index])
}

fn bindings_in<'code>(dart: &DartCode<'code>) -> BTreeMap<usize, Binding<'code>> {
    let counters: Vec<usize> = named_by(&LOOP_COUNTER, dart.code).iter().map(|counter| counter.index).collect();
    let typed = named_by(&TYPED, dart.code).into_iter().filter(|named| !WORDS_THAT_ARE_NO_TYPE.contains(&named.type_name));
    let untyped = named_by(&KEYWORD, dart.code).into_iter().chain(named_by(&CAUGHT, dart.code)).chain(closure_parameters(dart));
    let mut bindings: BTreeMap<usize, Binding<'code>> = untyped
        .chain(typed)
        .map(|named| {
            let is_loop_counter = counters.binary_search(&named.index).is_ok();
            (named.index, Binding::of(named.name).holding(held_by(dart.code, &named)).counting(is_loop_counter))
        })
        .collect();
    let functions = sorted_function_spans(dart);
    let brace_owners = enclosing_brace_starts(dart.code);
    let mut masks: HashMap<(bool, usize), u8> = HashMap::new();
    let mut bool_counts = vec![0_usize; functions.len()];
    for (&index, binding) in &bindings {
        if binding.holds == Holds::Truth
            && let Some(function_index) = enclosing_function_index(index, &functions)
        {
            bool_counts[function_index] += 1;
        }
        let bit = match binding.name {
            "x" => 1,
            "y" => 2,
            _ => continue,
        };
        *masks.entry(coordinate_scope_of(index, &functions, &brace_owners)).or_default() |= bit;
    }
    let coord_scopes: HashSet<(bool, usize)> = masks.into_iter().filter(|(_, mask)| *mask == 3).map(|(scope, _)| scope).collect();
    for (&index, binding) in &mut bindings {
        if matches!(binding.name, "x" | "y" | "z") && coord_scopes.contains(&coordinate_scope_of(index, &functions, &brace_owners)) {
            binding.is_coordinate = true;
        }
        if is_data_bool_in_dart(index, binding, dart.code, &functions, &bool_counts) {
            binding.is_data_bool = true;
        }
    }
    bindings
}

pub fn offsets_of(masked: &MaskedText, is_refused: impl Fn(&Binding) -> bool) -> Vec<usize> {
    let dart = DartCode::of(&masked.code);
    let mut dictated = dictated_ranges(&dart).into_iter().peekable();
    let mut dictated_until = 0;
    let mut offsets = Vec::new();
    for (index, binding) in bindings_in(&dart) {
        while let Some(range) = dictated.next_if(|range| range.start < index) {
            dictated_until = dictated_until.max(range.end);
        }
        if index >= dictated_until && is_refused(&binding) {
            offsets.push(index);
        }
    }
    offsets
}
