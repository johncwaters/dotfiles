use super::bounds::{INSPECTING_CALLS, names_a_cap_or_a_clock};
use super::facts::{change_at, encloses};
use super::replies::{HARMLESS_BUILTINS, callee_of};
use super::syntax::LoopSyntax;
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_PLACES_IN_A_HELPER: usize = 200;
const OWN_OBJECTS: [&str; 5] = ["this", "self", "Self", "cls", "super"];
const NEGATIONS: [&str; 2] = ["!", "not"];
pub const MEMBERSHIP_CALLS: [&str; 10] = ["includes", "has", "contains", "startsWith", "endsWith", "startswith", "endswith", "starts_with", "ends_with", "test"];
const FIXED_LISTS: [&str; 9] = ["array", "string", "number", "regex", "new_expression", "list", "tuple", "set", "integer"];

pub struct Followed<'source> {
    callee: Range<usize>,
    pub body: Place<'source>,
    pub is_negated: bool,
}

pub struct Helpers<'source> {
    syntax: &'static LoopSyntax,
    functions_by_name: HashMap<&'source str, Vec<Place<'source>>>,
    values_by_name: HashMap<&'source str, Vec<Option<Place<'source>>>>,
}

fn name_of<'source>(syntax: &LoopSyntax, function: Place<'source>) -> Option<&'source str> {
    let holding = || function.parent().and_then(|holder| change_at(syntax, holder)).filter(|change| change.value == Some(function));
    function.field("name").map(Place::text).or_else(|| holding().and_then(|change| change.names.first().copied()))
}

fn helper_called_by(callee: Place<'_>) -> Option<&str> {
    let (owner, name) = callee.text().rsplit_once('.').unwrap_or(("", callee.text()));
    (owner.is_empty() || OWN_OBJECTS.contains(&owner)).then_some(name)
}

fn is_negated(call: Place) -> bool {
    let mut holders = std::iter::successors(call.parent(), |holder| holder.parent()).skip_while(|holder| holder.kind() == "parenthesized_expression");
    holders.next().and_then(Place::first_child).is_some_and(|operator| NEGATIONS.contains(&operator.text()))
}

impl<'source> Followed<'source> {
    pub fn names(&self, part: Place) -> bool {
        encloses(&self.callee, &part.range())
    }

    pub fn callee(&self) -> &Range<usize> {
        &self.callee
    }
}

impl<'source> Helpers<'source> {
    pub fn read_in(tree: &'source SyntaxTree<'source>, syntax: &'static LoopSyntax) -> Self {
        let mut helpers = Self { syntax, functions_by_name: HashMap::new(), values_by_name: HashMap::new() };
        for place in tree.places() {
            if syntax.functions.contains(&place.kind()) {
                helpers.functions_by_name.entry(name_of(syntax, place).unwrap_or_default()).or_default().push(place);
            }
            let Some(change) = change_at(syntax, place) else {
                continue;
            };
            for name in change.names {
                helpers.values_by_name.entry(name).or_default().push(change.value);
            }
        }
        helpers
    }

    pub fn followed_in(&self, condition: Place<'source>) -> Vec<Followed<'source>> {
        let calls = condition.within().take(MAX_PLACES_IN_A_HELPER).filter(|part| self.syntax.is_call(*part));
        calls.filter_map(|call| self.followed(call)).collect()
    }

    fn followed(&self, call: Place<'source>) -> Option<Followed<'source>> {
        let callee = call.field("function")?;
        let [helper] = self.functions_by_name.get(helper_called_by(callee)?)?.as_slice() else {
            return None;
        };
        let body = helper.field("body").filter(|_| self.judges_only_its_parameters(*helper))?;
        Some(Followed { callee: callee.range(), body, is_negated: is_negated(call) })
    }

    fn is_a_fixed_list(&self, name: &str) -> bool {
        matches!(self.values_by_name.get(name).map(Vec::as_slice), Some([Some(value)]) if FIXED_LISTS.contains(&value.kind()))
    }

    fn judges_only_its_parameters(&self, helper: Place<'source>) -> bool {
        let syntax = self.syntax;
        let (Some(parameters), Some(body)) = (helper.field("parameters").or_else(|| helper.field("parameter")), helper.field("body")) else {
            return false;
        };
        let parts = || body.within().take(MAX_PLACES_IN_A_HELPER);
        let declared: HashSet<&str> = parts().filter_map(|part| change_at(syntax, part)).filter(|change| !change.is_step).flat_map(|change| change.names).collect();
        let given: HashSet<&str> = syntax.names_read_in(parameters).filter(|name| !OWN_OBJECTS.contains(name)).collect();
        let is_a_constant = |name: &str| name.starts_with(|letter: char| letter.is_ascii_uppercase());
        let is_known = |name: &str| given.contains(name) || declared.contains(name) || is_a_constant(name) || HARMLESS_BUILTINS.contains(&name) || self.is_a_fixed_list(name);
        let is_judging_call = |call: Place| callee_of(call).is_some_and(|callee| INSPECTING_CALLS.contains(&callee) || MEMBERSHIP_CALLS.contains(&callee) || HARMLESS_BUILTINS.contains(&callee));
        let reaches_outside = |part: Place| {
            syntax.is_await(part)
                || syntax.steps.contains(&part.kind())
                || syntax.raise_kind == part.kind()
                || syntax.is_call(part) && !is_judging_call(part)
                || syntax.is_name_read(part) && !is_known(part.text())
                || part.first_child().is_none() && (OWN_OBJECTS.contains(&part.text()) || names_a_cap_or_a_clock(part.text()))
        };
        body.within().nth(MAX_PLACES_IN_A_HELPER).is_none() && declared.iter().all(|name| !given.contains(name) && !name.contains('.')) && !parts().any(reaches_outside)
    }
}
