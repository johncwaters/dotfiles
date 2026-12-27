use crate::language::Language;
use crate::text::{blanked, first_word_of, floor_boundary, is_word_byte};
use std::ops::Range;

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

fn find_tag_close(text: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (index, byte) in text.bytes().enumerate() {
        if let Some(open) = quote {
            if byte == open {
                quote = None;
            }
            continue;
        }
        if matches!(byte, b'"' | b'\'') {
            quote = Some(byte);
            continue;
        }
        if byte == b'>' {
            return Some(index);
        }
    }
    None
}

fn element_from<'markup>(markup: &'markup str, closings: &[usize], name_end: usize) -> Option<Element<'markup>> {
    let attributes_length = find_tag_close(window(&markup[name_end..], MAX_ATTRIBUTES_BYTES + 1))?;
    let attributes = &markup[name_end..name_end + attributes_length];
    let body_start = name_end + attributes_length + 1;
    if attributes.ends_with('/') {
        return Some(Element { attributes, body: body_start..body_start });
    }
    let body_end = *closings.get(closings.partition_point(|closing| *closing < body_start))?;
    Some(Element { attributes, body: body_start..body_end })
}

fn elements_named<'markup>(markup: &'markup str, name: &str) -> Vec<Element<'markup>> {
    let lowered = markup.to_ascii_lowercase();
    let closing_tag = format!("</{name}");
    let is_whole_name = |closing: &usize| !lowered.as_bytes().get(closing + closing_tag.len()).is_some_and(|byte| is_word_byte(*byte));
    let closings: Vec<usize> = lowered.match_indices(&closing_tag).map(|(closing, _)| closing).filter(is_whole_name).collect();
    let mut elements: Vec<Element> = Vec::new();
    for (start, opening) in lowered.match_indices(&format!("<{name}")) {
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

pub fn is_markup(language: Language) -> bool {
    matches!(language, Language::Markup | Language::Astro)
}

pub fn script_language(markup: &str) -> Language {
    let is_jsx = elements_named(markup, "script").iter().any(|element| {
        let mut declared = ["type", "lang"].into_iter().filter_map(|name| attribute_value(element.attributes, name));
        declared.any(|kind| JSX_TYPES.contains(&kind.strip_prefix("text/").unwrap_or(&kind)))
    });
    if is_jsx { Language::Tsx } else { Language::TypeScript }
}

fn script_ranges(markup: &str, language: Language) -> Vec<Range<usize>> {
    let front_matter = if language == Language::Astro { front_matter_in(markup) } else { None };
    let elements = elements_named(markup, "script").into_iter().filter(|element| is_code(element.attributes)).map(|element| element.body);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for range in front_matter.into_iter().chain(elements).filter(|range| range.start <= range.end) {
        if ranges.last().is_none_or(|earlier| earlier.end <= range.start) {
            ranges.push(range);
        }
    }
    ranges
}

pub fn only(text: &str, ranges: &[Range<usize>]) -> String {
    let mut kept = String::with_capacity(text.len());
    for range in ranges {
        kept.push_str(&blanked(&text[kept.len()..range.start]));
        kept.push_str(&text[range.clone()]);
    }
    kept
}

fn without(text: &str, ranges: &[Range<usize>]) -> String {
    let mut kept = String::with_capacity(text.len());
    for range in ranges {
        kept.push_str(&text[kept.len()..range.start]);
        kept.push_str(&blanked(&text[range.clone()]));
    }
    kept.push_str(&text[kept.len()..]);
    kept
}

fn style_language(attributes: &str) -> Language {
    let is_nested = attribute_value(attributes, "lang").is_some_and(|name| ["scss", "sass", "less"].contains(&name.as_str()));
    if is_nested { Language::NestedCss } else { Language::Css }
}

pub fn scripts_in(markup: &str, language: Language, is_templated: bool) -> Vec<String> {
    let readable = |script: &str| if is_templated { without_template_tags(script) } else { script.to_owned() };
    script_ranges(markup, language).into_iter().map(|range| readable(&markup[range])).collect()
}

pub fn scripts_with_offsets(markup: &str, language: Language) -> String {
    only(markup, &script_ranges(markup, language))
}

pub fn styles_in(markup: &str) -> Vec<(Language, String)> {
    let styles = elements_named(markup, "style").into_iter();
    styles.map(|style| (style_language(style.attributes), markup[style.body].to_owned())).collect()
}

pub fn outside_code(markup: &str, language: Language) -> String {
    let outside_scripts = without(markup, &script_ranges(markup, language));
    let styles: Vec<Range<usize>> = elements_named(&outside_scripts, "style").into_iter().map(|style| style.body).collect();
    without(&outside_scripts, &styles)
}
