use super::attributes::attributes_in;
use crate::pattern::Pattern;
use std::collections::HashMap;
use std::ops::Range;

const LABEL_ATTRIBUTES: [&str; 7] = ["label", "text", "children", "title", "content", ":label", "v-bind:label"];
const BUTTON_NAMES: [&str; 4] = ["Button", "button", "btn", "Btn"];

static BUTTON_ROLE: Pattern = Pattern::new(r#"^(?:"button"|'button'|\{\s*["'`]button["'`]\s*\})$"#);
static PROGRESS_WORD: Pattern = Pattern::new(concat!(
    r"\b(?:Loading|Saving|Submitting|Sending|Deleting|Updating|Creating|Publishing|Processing|Uploading|Analy[sz]ing|Generating",
    r"|Exporting|Importing|Syncing|Connecting|Committing|Retrying|Fetching|Applying)\b|\b[A-Za-z]+ing\s*(?:\.\.\.|…)"
));
static CHOSEN_TEXT: Pattern = Pattern::new(r#"\{[^{}]*\?\s*["'`][^{}]*:\s*["'`][^{}]*\}"#);
static COUNT: Pattern = Pattern::new(r"\{[^{}]*(?:\b\w*[cC]ount\b|\.length\b|\b\w*[tT]otal\w*\b|\.size\b)[^{}]*\}");
static SPINNER: Pattern =
    Pattern::new(r"(?i)<(?:[A-Z][\w.]*)?(?:Spinner|Loader|CircularProgress|ProgressCircular|ProgressIndicator)\b|<[a-z]+-(?:spinner|loader|progress-circular)\b|\banimate-spin\b|\bspinner\b");

static SPINNER_VALUE: Pattern = Pattern::new(r"(?i)\{[^{}]*\b(?:spinner|animate-spin)\b[^{}]*\}");
static GENERIC_LABEL: Pattern = Pattern::new(r"(?i)^(?:submit|ok|confirm)[.!]*$");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Opening,
    SelfClosing,
    Closing,
}

pub struct Tag<'text> {
    pub range: Range<usize>,
    pub name: &'text str,
    pub attributes: &'text str,
    pub shape: Shape,
}

struct Button {
    start: usize,
    label: String,
    attribute_labels: Vec<String>,
    inner_text: String,
    tags: String,
    is_whole: bool,
}

struct OpenElement<'text> {
    name: &'text str,
    button: Option<usize>,
}

#[derive(Default)]
struct Page<'text> {
    buttons: Vec<Button>,
    open_elements: Vec<OpenElement<'text>>,
    open_depths_by_name: HashMap<&'text str, Vec<usize>>,
}

fn is_button_name(name: &str) -> bool {
    BUTTON_NAMES
        .iter()
        .filter_map(|button_name| name.strip_suffix(button_name))
        .any(|before| before.is_empty() || before.ends_with(|letter: char| letter.is_ascii_lowercase() || ".-".contains(letter)))
}

impl Button {
    fn opened_by(tag: &Tag, written: &str) -> Option<Self> {
        let attributes = attributes_in(tag.attributes);
        let has_button_role = || attributes.iter().any(|attribute| attribute.name == "role" && BUTTON_ROLE.matches(attribute.value));
        if !is_button_name(tag.name) && !has_button_role() {
            return None;
        }
        let labels = attributes.iter().filter(|attribute| LABEL_ATTRIBUTES.contains(&attribute.name)).map(|attribute| format!("{}\n", attribute.value));
        let attribute_labels = attributes
            .iter()
            .filter(|attribute| LABEL_ATTRIBUTES.contains(&attribute.name) && attribute.name != "title")
            .filter_map(|attribute| extract_attribute_label(attribute.name, attribute.value))
            .collect();
        Some(Self {
            start: tag.range.start,
            label: labels.collect(),
            attribute_labels,
            inner_text: String::new(),
            tags: written.to_owned(),
            is_whole: tag.shape == Shape::SelfClosing,
        })
    }

    fn carries_state(&self) -> bool {
        [&PROGRESS_WORD, &CHOSEN_TEXT, &COUNT, &SPINNER_VALUE].iter().any(|state| state.matches(&self.label)) || SPINNER.matches(&self.tags)
    }

    fn has_generic_label(&self) -> bool {
        let has_generic_attr = self.attribute_labels.iter().any(|text| GENERIC_LABEL.matches(text));
        let has_generic_inner = extract_inner_label(&self.inner_text).is_some_and(|text| GENERIC_LABEL.matches(text));
        has_generic_attr || has_generic_inner
    }
}

fn strip_quotes(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix("\\\"").and_then(|rest| rest.strip_suffix("\\\"")) {
        return Some(inner.trim());
    }
    if let Some(inner) = trimmed.strip_prefix("\\'").and_then(|rest| rest.strip_suffix("\\'")) {
        return Some(inner.trim());
    }
    for quote in ['"', '\'', '`'] {
        if let Some(inner) = trimmed.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote)) {
            return Some(inner.trim());
        }
    }
    None
}

fn extract_braced_literal(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix("{{")
        .and_then(|rest| rest.strip_suffix("}}"))
        .or_else(|| trimmed.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')))?;
    strip_quotes(inner)
}

fn extract_attribute_label(name: &str, value: &str) -> Option<String> {
    let trimmed = value.trim();
    if name == ":label" || name == "v-bind:label" {
        return strip_quotes(trimmed).and_then(strip_quotes).map(str::to_owned);
    }
    if trimmed.starts_with('{') {
        return extract_braced_literal(trimmed).map(str::to_owned);
    }
    strip_quotes(trimmed).map(str::to_owned)
}

fn extract_inner_label(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') {
        return extract_braced_literal(trimmed);
    }
    Some(trimmed)
}

impl<'text> Page<'text> {
    fn innermost_button(&mut self) -> Option<&mut Button> {
        let index = self.open_elements.last()?.button?;
        self.buttons.get_mut(index)
    }

    fn close(&mut self, name: &str) {
        let Some(depth) = self.open_depths_by_name.get(name).and_then(|depths| depths.last().copied()) else {
            return;
        };
        let closed_button = self.open_elements[depth].button;
        let is_opened_here = depth.checked_sub(1).and_then(|outer| self.open_elements[outer].button) != closed_button;
        if let Some(button) = closed_button.filter(|_| is_opened_here).and_then(|index| self.buttons.get_mut(index)) {
            button.is_whole = true;
        }
        for element in self.open_elements.drain(depth..) {
            self.open_depths_by_name.entry(element.name).and_modify(|depths| {
                depths.pop();
            });
        }
    }

    fn open(&mut self, tag: &Tag<'text>, written: &str) {
        let opened = Button::opened_by(tag, written);
        let enclosing = self.open_elements.last().and_then(|element| element.button);
        let button = if opened.is_some() { Some(self.buttons.len()) } else { enclosing };
        self.buttons.extend(opened);
        if tag.shape == Shape::SelfClosing {
            return;
        }
        self.open_depths_by_name.entry(tag.name).or_default().push(self.open_elements.len());
        self.open_elements.push(OpenElement { name: tag.name, button });
    }

    fn read_tag(&mut self, tag: &Tag<'text>, written: &str) {
        if let Some(button) = self.innermost_button() {
            button.tags.push_str(written);
            button.label.push(' ');
            button.inner_text.push(' ');
        }
        if tag.shape == Shape::Closing {
            return self.close(tag.name);
        }
        self.open(tag, written);
    }
}

fn buttons_in<'text>(text: &'text str, tags: impl IntoIterator<Item = Tag<'text>>) -> Vec<Button> {
    let mut page = Page::default();
    let mut read_until = 0;
    for tag in tags {
        if let Some(button) = page.innermost_button() {
            let chunk = &text[read_until..tag.range.start];
            button.label.push_str(chunk);
            button.inner_text.push_str(chunk);
        }
        read_until = tag.range.end;
        page.read_tag(&tag, &text[tag.range.clone()]);
    }
    page.buttons
}

pub fn stateful_buttons<'text>(text: &'text str, tags: impl IntoIterator<Item = Tag<'text>>) -> Vec<usize> {
    buttons_in(text, tags).into_iter().filter(|button| button.is_whole && button.carries_state()).map(|button| button.start).collect()
}

pub fn generic_buttons<'text>(text: &'text str, tags: impl IntoIterator<Item = Tag<'text>>) -> Vec<usize> {
    buttons_in(text, tags).into_iter().filter(|button| button.is_whole && button.has_generic_label()).map(|button| button.start).collect()
}
