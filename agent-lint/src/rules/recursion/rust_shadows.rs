use super::reaches::Reaches;
use crate::source::syntax::Place;
use std::ops::Range;

const MAX_CONDITION_DEPTH: usize = 200;

fn first_named(place: Place<'_>) -> Option<Place<'_>> {
    place.children().find(|child| child.is_named())
}

fn bound_patterns(holder: Place<'_>) -> Vec<Place<'_>> {
    match holder.kind() {
        "use_declaration" => vec![holder],
        "closure_parameters" => holder.children().filter(|child| child.is_named() && child.kind() != "parameter").collect(),
        "match_pattern" => first_named(holder).into_iter().collect(),
        "parameter" | "let_declaration" | "for_expression" | "let_condition" => holder.field("pattern").into_iter().collect(),
        _ => Vec::new(),
    }
}

fn reach_of_condition(condition: Place) -> Range<usize> {
    let outer = std::iter::successors(condition.parent(), |place| place.parent()).take(MAX_CONDITION_DEPTH);
    let branch = outer.into_iter().find(|place| matches!(place.kind(), "if_expression" | "while_expression" | "match_arm"));
    let reached = branch.and_then(|known| known.field("consequence").or_else(|| known.field("body"))).or(branch).unwrap_or(condition);
    condition.range().end..reached.range().end
}

fn reach_of(holder: Place) -> Option<Range<usize>> {
    let parent = holder.parent()?;
    match holder.kind() {
        "parameter" => Some(parent.parent()?.range()),
        "closure_parameters" => Some(parent.range()),
        "let_declaration" => Some(holder.range().end..parent.range().end),
        "for_expression" => Some(holder.field("body")?.range()),
        "match_pattern" => Some(first_named(holder)?.range().end..parent.range().end),
        "let_condition" => Some(reach_of_condition(holder)),
        "use_declaration" => (parent.kind() == "block").then(|| parent.range()),
        _ => None,
    }
}

pub fn record_shadows<'source>(shadows: &mut Reaches<'source>, holder: Place<'source>, function: usize) {
    let patterns = bound_patterns(holder);
    let Some(reach) = reach_of(holder).filter(|_| !patterns.is_empty()) else {
        return;
    };
    let names = patterns.into_iter().flat_map(Place::within).filter(|place| matches!(place.kind(), "identifier" | "shorthand_field_identifier"));
    for name in names {
        shadows.add(function, name.text(), reach.clone());
    }
}
