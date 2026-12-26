use crate::language::Language;
use crate::text::{blanked, first_word_of, floor_boundary, is_word_byte};
use std::ops::Range;

const MARKUP_EXTENSIONS: [&str; 5] = ["vue", "svelte", "astro", "html", "htm"];
const TEMPLATED_EXTENSIONS: [&str; 2] = ["html", "htm"];
const JSX_TYPES: [&str; 3] = ["babel", "jsx", "tsx"];
const CODE_TYPES: [&str; 8] = ["module", "javascript", "ecmascript", "typescript", "babel", "jsx", "tsx", "ts"];
const MAX_ATTRIBUTES_BYTES: usize = 500;
const MAX_TEMPLATE_TAG_BYTES: usize = 300;
const TEMPLATE_TAGS: [(&str, &str); 3] = [("{%", "%}"), ("{#", "#}"), ("{{", "}}")];

struct Element<'markup> {
    attributes: &'markup str,
    body: Range<usize>,
}

fn attribute_value(attributes: &str, name: &str) -> Option<String> {
    let lowered = attributes.to_ascii_lowercase();
    let named = lowered.match_indices(name).find_map(|(start, _)| {
        let is_whole_name = !lowered[..start].ends_with(|letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter));
        let value = lowered[start + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        is_whole_name.then(|| value.trim_start_matches(['"', '\'']))
    })?;
    let end = named.find(|letter: char| letter.is_whitespace() || "\"'>".contains(letter)).unwrap_or(named.len());
    Some(named[..end].to_owned())
}

fn is_code(attributes: &str) -> bool {
    attribute_value(attributes, "type").is_none_or(|kind| {
        let subtype = kind.strip_prefix("text/").or(kind.strip_prefix("application/")).unwrap_or(&kind);
        CODE_TYPES.contains(&subtype.strip_prefix("x-").unwrap_or(subtype))
    })
}

fn window(text: &str, max_bytes: usize) -> &str {
    &text[..floor_boundary(text, max_bytes)]
}

fn element_from<'markup>(markup: &'markup str, closings: &[usize], name_end: usize) -> Option<Element<'markup>> {
    let attributes_length = window(&markup[name_end..], MAX_ATTRIBUTES_BYTES + 1).find('>')?;
    let body_start = name_end + attributes_length + 1;
    let body_end = *closings.get(closings.partition_point(|closing| *closing < body_start))?;
    Some(Element { attributes: &markup[name_end..name_end + attributes_length], body: body_start..body_end })
}

fn script_elements(markup: &str) -> Vec<Element<'_>> {
    let lowered = markup.to_ascii_lowercase();
    let is_whole_name = |closing: &usize| !lowered.as_bytes().get(closing + "</script".len()).is_some_and(|byte| is_word_byte(*byte));
    let closings: Vec<usize> = lowered.match_indices("</script").map(|(closing, _)| closing).filter(is_whole_name).collect();
    let mut elements: Vec<Element> = Vec::new();
    for (start, opening) in lowered.match_indices("<script") {
        let name_end = start + opening.len();
        let is_inside_the_last_one = elements.last().is_some_and(|element| start < element.body.end);
        if is_inside_the_last_one || !first_word_of(&lowered[name_end..]).is_empty() {
            continue;
        }
        elements.extend(element_from(markup, &closings, name_end));
    }
    elements
}

fn front_matter_in(markup: &str) -> Option<Range<usize>> {
    let after_fence = markup.strip_prefix("---")?;
    let end = after_fence.find("\n---")? + "---".len() + 1;
    Some("---".len()..end)
}

fn without_template_tags(script: &str) -> String {
    let mut readable = String::with_capacity(script.len());
    while readable.len() < script.len() {
        let rest = &script[readable.len()..];
        let tag = TEMPLATE_TAGS.iter().find_map(|(opening, closing)| {
            let length = window(rest, MAX_TEMPLATE_TAG_BYTES).strip_prefix(opening)?.find(closing)? + opening.len() + closing.len();
            (!rest[..length].contains('\n')).then(|| (*opening, blanked(&rest[..length])))
        });
        let Some((opening, blank)) = tag else {
            let next = rest.char_indices().nth(1).map_or(rest.len(), |(length, _)| length);
            readable.push_str(&rest[..next]);
            continue;
        };
        readable.push_str(if opening == "{{" { "_" } else { " " });
        readable.push_str(&blank[1..]);
    }
    readable
}

pub fn is_markup(extension: &str) -> bool {
    MARKUP_EXTENSIONS.contains(&extension)
}

pub fn script_language(markup: &str) -> Language {
    let is_jsx = script_elements(markup).iter().any(|element| {
        let mut declared = ["type", "lang"].into_iter().filter_map(|name| attribute_value(element.attributes, name));
        declared.any(|kind| JSX_TYPES.contains(&kind.strip_prefix("text/").unwrap_or(&kind)))
    });
    if is_jsx { Language::Tsx } else { Language::TypeScript }
}

pub fn scripts_in(markup: &str, extension: &str) -> String {
    let front_matter = if extension == "astro" { front_matter_in(markup) } else { None };
    let elements = script_elements(markup).into_iter().filter(|element| is_code(element.attributes)).map(|element| element.body);
    let mut scripts = String::with_capacity(markup.len());
    for range in front_matter.into_iter().chain(elements).filter(|range| range.start <= range.end) {
        if range.start < scripts.len() {
            continue;
        }
        scripts.push_str(&blanked(&markup[scripts.len()..range.start]));
        scripts.push_str(&markup[range]);
    }
    if TEMPLATED_EXTENSIONS.contains(&extension) { without_template_tags(&scripts) } else { scripts }
}
