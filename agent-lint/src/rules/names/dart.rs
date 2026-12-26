use super::binding::{Binding, Holds};
use crate::pattern::Pattern;
use crate::source::dart::{DartCode, just_before};
use crate::source::masked::MaskedText;
use std::collections::BTreeMap;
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
    type_name: &'code str,
    name: &'code str,
}

fn named_by<'code>(pattern: &Pattern, code: &'code str) -> Vec<Named<'code>> {
    let is_dictated = |start: usize| just_before(code, start).trim_end().ends_with("@override");
    let found = pattern.captures_in(code).into_iter().filter(|written| !is_dictated(written.range.start));
    let named = found.filter_map(|binding| {
        let (type_name, name) = (binding.group(1), binding.group(2));
        let index = binding.range.start + code[binding.range].rfind(name)?;
        Some(Named { index, type_name, name })
    });
    named.collect()
}

fn held_by(type_name: &str) -> Holds {
    match type_name {
        "bool" => Holds::Truth,
        "int" | "double" | "num" => Holds::Number,
        _ => Holds::Anything,
    }
}

fn closure_parameters<'code>(dart: &DartCode<'code>) -> Vec<Named<'code>> {
    let parameters = dart.functions.iter().filter(|function| function.name.is_empty()).flat_map(|function| function.parameters.iter().cloned());
    let named = parameters.map(|range| {
        let name = dart.code[range.clone()].trim();
        Named { index: range.end - dart.code[range].trim_start().len(), type_name: "", name }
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

fn bindings_in<'code>(dart: &DartCode<'code>) -> BTreeMap<usize, Binding<'code>> {
    let counters: Vec<usize> = named_by(&LOOP_COUNTER, dart.code).iter().map(|counter| counter.index).collect();
    let typed = named_by(&TYPED, dart.code).into_iter().filter(|named| !WORDS_THAT_ARE_NO_TYPE.contains(&named.type_name));
    let untyped = named_by(&KEYWORD, dart.code).into_iter().chain(named_by(&CAUGHT, dart.code)).chain(closure_parameters(dart));
    let bindings = untyped.chain(typed).map(|named| {
        let is_loop_counter = counters.binary_search(&named.index).is_ok();
        (named.index, Binding::of(named.name).holding(held_by(named.type_name)).counting(is_loop_counter))
    });
    bindings.collect()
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
