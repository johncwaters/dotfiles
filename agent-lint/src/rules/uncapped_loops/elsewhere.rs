use super::facts::{change_at, encloses};
use super::syntax::{LoopSyntax, Sharing};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_CHANGES_BY_NAME: usize = 50;
const MAX_FUNCTIONS_AROUND: usize = 16;
const CONSTRUCTORS: [&str; 2] = ["constructor", "__init__"];
const SHARING_STATEMENTS: [&str; 2] = ["global_statement", "nonlocal_statement"];

struct Function<'source> {
    range: Range<usize>,
    outer_index: Option<usize>,
    declared_names: HashSet<&'source str>,
    is_constructor: bool,
}

struct OuterChange {
    function_range: Range<usize>,
    scope_range: Range<usize>,
}

pub struct ChangesElsewhere<'source> {
    changes_by_name: HashMap<&'source str, Vec<OuterChange>>,
}

fn function_at<'source>(syntax: &LoopSyntax, place: Place<'source>, outer_index: Option<usize>) -> Function<'source> {
    let parameters = place.field("parameters").or_else(|| place.field("parameter"));
    Function {
        range: place.range(),
        outer_index,
        declared_names: parameters.into_iter().flat_map(|known| syntax.names_read_in(known)).collect(),
        is_constructor: place.field("name").is_some_and(|name| CONSTRUCTORS.contains(&name.text())),
    }
}

fn root_name_of(path: &str) -> &str {
    path.split('.').next().unwrap_or(path)
}

fn scope_range_of(functions: &[Function], changed_in: usize, name: &str, whole_file: &Range<usize>) -> Range<usize> {
    let around = std::iter::successors(functions.get(changed_in), |function| function.outer_index.and_then(|index| functions.get(index)));
    let declaring = around.take(MAX_FUNCTIONS_AROUND).find(|function| function.declared_names.contains(root_name_of(name)));
    declaring.map_or_else(|| whole_file.clone(), |function| function.range.clone())
}

impl<'source> ChangesElsewhere<'source> {
    pub fn read_in(tree: &'source SyntaxTree<'source>, syntax: &'static LoopSyntax) -> Self {
        let mut functions: Vec<Function> = Vec::new();
        let mut open_indexes: Vec<usize> = Vec::new();
        let mut changes: Vec<(usize, &'source str)> = Vec::new();
        for place in tree.places().filter(|_| syntax.sharing != Sharing::Nothing) {
            while open_indexes.pop_if(|index| functions[*index].range.end <= place.start()).is_some() {}
            if syntax.functions.contains(&place.kind()) {
                functions.push(function_at(syntax, place, open_indexes.last().copied()));
                open_indexes.push(functions.len() - 1);
                continue;
            }
            let Some(function_index) = open_indexes.last().copied().filter(|index| !functions[*index].is_constructor) else {
                continue;
            };
            if SHARING_STATEMENTS.contains(&place.kind()) {
                changes.extend(syntax.names_read_in(place).map(|name| (function_index, name)));
            }
            let Some(change) = change_at(syntax, place) else {
                continue;
            };
            if syntax.declarations.contains(&place.kind()) {
                functions[function_index].declared_names.extend(&change.names);
            }
            let is_shared = |name: &&str| syntax.sharing == Sharing::Closures || name.contains('.');
            changes.extend(change.names.into_iter().filter(is_shared).map(|name| (function_index, name)));
        }
        let whole_file = 0..tree.text.len();
        let mut changes_by_name: HashMap<&str, Vec<OuterChange>> = HashMap::new();
        for (function_index, name) in changes {
            let known = changes_by_name.entry(name).or_default();
            if known.len() <= MAX_CHANGES_BY_NAME {
                known.push(OuterChange { function_range: functions[function_index].range.clone(), scope_range: scope_range_of(&functions, function_index, name, &whole_file) });
            }
        }
        Self { changes_by_name }
    }

    pub fn may_end(&self, loop_range: &Range<usize>, condition_names: impl Iterator<Item = &'source str>) -> bool {
        let is_reached = |change: &OuterChange| !encloses(&change.function_range, loop_range) && encloses(&change.scope_range, loop_range);
        condition_names.filter_map(|name| self.changes_by_name.get(name)).any(|changes| changes.len() > MAX_CHANGES_BY_NAME || changes.iter().any(is_reached))
    }
}
