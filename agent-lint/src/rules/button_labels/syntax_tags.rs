use super::buttons::{Shape, Tag, generic_buttons, stateful_buttons};
use super::markup_tags;
use crate::source::syntax::{Place, SyntaxTree};

const UNSHOWN_KINDS: [&str; 3] = ["string", "template_string", "comment"];

fn shape_of(place: Place) -> Option<Shape> {
    match place.kind() {
        "jsx_opening_element" => Some(Shape::Opening),
        "jsx_self_closing_element" => Some(Shape::SelfClosing),
        "jsx_closing_element" => Some(Shape::Closing),
        _ => None,
    }
}

fn tag_at(place: Place<'_>) -> Option<Tag<'_>> {
    let shape = shape_of(place)?;
    let name = place.field("name");
    let written = place.text();
    let name_end = name.map_or(1, |known| known.range().end - place.start());
    let attributes = written[name_end..].trim_end_matches('>').trim_end_matches('/');
    Some(Tag { range: place.range(), name: name.map_or("", Place::text), attributes, shape })
}

fn tags_by_enclosing_tag<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Vec<Tag<'tree>>> {
    let mut groups = vec![Vec::new()];
    let mut enclosing: Vec<(usize, usize)> = Vec::new();
    for tag in tree.places().filter_map(tag_at) {
        while enclosing.pop_if(|(end, _)| *end <= tag.range.start).is_some() {}
        let group = enclosing.last().map_or(0, |(_, attribute_group)| *attribute_group);
        enclosing.push((tag.range.end, groups.len()));
        groups[group].push(tag);
        groups.push(Vec::new());
    }
    groups
}

fn tags_outside_quotes<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<Tag<'tree>> {
    let unshown = tree.outermost_ranges_of(&UNSHOWN_KINDS);
    let is_unshown = |offset: usize| unshown.get(unshown.partition_point(|range| range.end <= offset)).is_some_and(|range| range.start <= offset);
    markup_tags::tags_in(tree.text).into_iter().filter(|tag| !is_unshown(tag.range.start)).collect()
}

fn collect_buttons<'tree>(tree: &'tree SyntaxTree<'tree>, select: fn(&'tree str, Vec<Tag<'tree>>) -> Vec<usize>) -> Vec<usize> {
    if tree.is_broken() {
        return select(tree.text, tags_outside_quotes(tree));
    }
    let mut offsets: Vec<usize> = tags_by_enclosing_tag(tree).into_iter().flat_map(|tags| select(tree.text, tags)).collect();
    offsets.sort_unstable();
    offsets
}

pub fn stateful_buttons_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    collect_buttons(tree, stateful_buttons)
}

pub fn generic_buttons_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    collect_buttons(tree, generic_buttons)
}
