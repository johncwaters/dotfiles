use super::attributes::attributes_in;
use super::template_branches::{has_stateful_child_branch, has_stateful_svelte_if};
use crate::pattern::Pattern;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const VISIBLE_LABEL_ATTRIBUTES: [&str; 9] = ["label", "text", "children", "content", ":label", "v-bind:label", "value", ":value", "v-bind:value"];
const A11Y_LABEL_ATTRIBUTES: [&str; 6] = ["aria-label", ":aria-label", "v-bind:aria-label", "title", ":title", "v-bind:title"];
const BUTTON_NAMES: [&str; 4] = ["Button", "button", "btn", "Btn"];
const SUBMIT_TYPES: [&str; 3] = ["submit", "button", "reset"];

static PROGRESS_LABEL: Pattern = Pattern::new(concat!(
    r"(?i)^(?:Still\s+)?(?:Loading|Saving|Submitting|Sending|Deleting|Updating|Creating|Publishing|Processing|Uploading|Analy[sz]ing|Generating",
    r"|Exporting|Importing|Syncing|Connecting|Committing|Retrying|Fetching|Applying|Downloading|Installing|Building|Deploying",
    r"|Checking|Validating|Verifying|Searching|Authenticating|Signing\s+(?:in|out)|Logging\s+(?:in|out)|Working|Waiting|Please\s+wait|In\s+progress)",
    r"(?:\s*(?:\.\.\.|…)|(?:\s+[A-Za-z0-9_%/-]+){1,3}\s*(?:\.\.\.|…))?$",
    r"|(?i)^[A-Za-z]{3,}ing\s*(?:\.\.\.|…)$",
));
static CHOSEN_TEXT: Pattern = Pattern::new(r#"\{((?:[^{}?]|\{[^{}]*\})*)\?((?:[^{}:]|\{[^{}]*\})*):((?:[^{}]|\{[^{}]*\})*)\}"#);
static REACTIVE_EXPR: Pattern = Pattern::new(r#"\{[^{}]*&&[^{}]*\}|\{[^{}]*`[^`]*\$\{[^{}]+\}[^`]*`[^{}]*\}|\{\{\s*[A-Za-z_$][\w$.]*\s*\(\s*[^'"`)\s][^)]*\)\s*\}\}"#);
static STATEFUL_A11Y_EXPR: Pattern = Pattern::new(r#"\{[^{}]*&&[^{}]*\}|\{\{\s*[A-Za-z_$][\w$.]*\s*\(\s*[^'"`)\s][^)]*\)\s*\}\}"#);
static FALLBACK_EXPR: Pattern = Pattern::new(r"\{\s*([^{}]*?)\s*(\?\?|\|\|)\s*([^{}]*?)\s*\}");
pub(super) static PLAIN_PROP_LHS: Pattern = Pattern::new(r"^[A-Za-z_$][\w$]*(?:\??\.[A-Za-z_$][\w$]*)*$");
static STATE_LOOKUP: Pattern = Pattern::new(concat!(
    r#"\{[^{}]*(?:(?:[A-Za-z_$][\w$]*|\]|\))\s*\[([^\[\]'"`]*[A-Za-z_$][^\[\]'"`]*)\]"#,
    r#"|\.(?:get|at)\(([^()'"`]*[A-Za-z_$][^()'"`]*)\))[^{}]*\}"#,
    r#"|\{\s*\(?\s*\{[^{}]*\}\s*\)?\s*\[([^\[\]'"`]*[A-Za-z_$][^\[\]'"`]*)\]\s*\}"#,
));
static COUNT: Pattern = Pattern::new(concat!(
    r"\{[^{}]*(?:(?:\b|_)count\b|(?:\b|[a-z0-9_])Count\b|(?:\b|_)COUNT\b|\.length\b|\.size\b",
    r"|(?:\b|_)total(?:\b|_|[A-Z])|(?:\b|[a-z0-9_])Total(?:\b|_|[A-Z])|(?:\b|_)TOTAL(?:\b|_))[^{}]*\}"
));
static SPINNER: Pattern = Pattern::new(concat!(
    r"(?i)<(?:[A-Z][\w.]*)?(?:Spinner\w*|Loader\w*|CircularProgress|ProgressCircular|ProgressIndicator|ActivityIndicator|ProgressBar|LinearProgress|Skeleton)\b",
    r"|<[a-z]+-(?:spinner|loader|progress-circular|progress)\b|<progress\b|\brole\s*=\s*['\x22](?:progressbar|status)['\x22]",
    r"|\banimate-(?:spin|pulse|bounce)\b|\bspinner\b|\bv-text\s*=|<Show\b|<Switch\b",
    r"|\b(?:is)?[lL]oading\s*=\s*\{|\b(?::|v-bind:)loading\s*=",
));
static SPINNER_VALUE: Pattern = Pattern::new(r"(?i)\{[^{}]*\b(?:spinner|animate-(?:spin|pulse|bounce))\b[^{}]*\}");
pub(super) static SINGLE_INTERPOLATION: Pattern = Pattern::new(r"^\{\{?\s*([A-Za-z_$][\w$]*)\s*\}?\}$");
static GENERIC_LABEL: Pattern = Pattern::new(r"(?i)^(?:submit|ok|confirm)[.!]*$");
static BOOL_STATE_NAME: Pattern = Pattern::new(r"^(?:is|has|can|should)[A-Z_]|^(?:loading|saving|busy|pending|submitting|disabled|fetching|running)$");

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
    a11y_label: String,
    has_non_empty_visible_attr: bool,
    attribute_labels: Vec<String>,
    inner_text: String,
    tags: String,
    child_tags: String,
    is_whole: bool,
    is_combobox: bool,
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

fn is_named_attr(name: &str, target: &str) -> bool {
    let stripped = name.strip_prefix(':').or_else(|| name.get(..7).filter(|prefix| prefix.eq_ignore_ascii_case("v-bind:")).and_then(|_| name.get(7..))).unwrap_or(name);
    stripped.eq_ignore_ascii_case(target)
}

fn is_submit_input(name: &str, attributes: &[super::attributes::Attribute<'_>]) -> bool {
    if !name.eq_ignore_ascii_case("input") {
        return false;
    }
    attributes.iter().any(|attribute| {
        is_named_attr(attribute.name, "type") && extract_attribute_label(attribute.name, attribute.value).is_some_and(|value| SUBMIT_TYPES.iter().any(|kind| value.eq_ignore_ascii_case(kind)))
    })
}

fn is_vue_binding(name: &str) -> bool {
    name.starts_with(':') || name.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("v-bind:"))
}

fn unwrap_progress_text(raw: &str) -> Cow<'_, str> {
    let mut current = raw.trim();
    if let Some(prefix) = current.strip_suffix("...").or_else(|| current.strip_suffix('…'))
        && let Some(braced) = extract_braced_literal(prefix)
    {
        return Cow::Owned(format!("{braced}..."));
    }
    if let Some(braced) = extract_braced_literal(current) {
        current = braced;
    }
    for _ in 0..3 {
        let Some(inner) = strip_quotes(current) else {
            break;
        };
        current = inner;
    }
    Cow::Borrowed(current.trim_matches(['"', '\'', '`']).trim())
}

pub(super) fn has_progress_label(label: &str) -> bool {
    for line in label.lines() {
        let cleaned = unwrap_progress_text(line);
        if !cleaned.is_empty() && PROGRESS_LABEL.matches(&cleaned) {
            return true;
        }
    }
    false
}

fn uses_stateful_binding(label: &str, stateful_vars: &HashSet<&str>) -> bool {
    if stateful_vars.is_empty() {
        return false;
    }
    for line in label.lines() {
        let trimmed = line.trim();
        if let Some(found) = SINGLE_INTERPOLATION.captures_in(trimmed).first()
            && stateful_vars.contains(found.group(1))
        {
            return true;
        }
    }
    false
}

pub(super) fn is_bool_state_name(name: &str) -> bool {
    BOOL_STATE_NAME.matches(name.rsplit(['.', '?']).next().unwrap_or(name))
}

fn has_embedded_progress_literal(label: &str) -> bool {
    let mut rest = label;
    while let Some(open) = rest.find(['"', '\'', '`']) {
        let (quote, after) = (rest.as_bytes()[open], &rest[open + 1..]);
        let Some(end) = after.bytes().enumerate().find(|&(index, byte)| byte == quote && after.as_bytes().get(index.wrapping_sub(1)) != Some(&b'\\')).map(|(index, _)| index) else {
            return false;
        };
        if is_progress_caption(&after[..end]) {
            return true;
        }
        rest = &after[end + 1..];
    }
    false
}

fn is_safe_fallback(left: &str, operator: &str, right: &str, stateful_vars: &HashSet<&str>) -> bool {
    let Some(fixed_text) = strip_quotes(right) else {
        return false;
    };
    if fixed_text.contains("${") || PROGRESS_LABEL.matches(fixed_text) {
        return false;
    }
    let trimmed_left = left.trim();
    if !PLAIN_PROP_LHS.matches(trimmed_left) {
        return false;
    }
    let root = trimmed_left.split(['.', '?']).next().unwrap_or(trimmed_left);
    let leaf = trimmed_left.rsplit(['.', '?']).next().unwrap_or(trimmed_left);
    if stateful_vars.contains(root) {
        return false;
    }
    !(operator == "||" && (is_bool_state_name(root) || is_bool_state_name(leaf)))
}

fn has_reactive_fallback(label: &str, stateful_vars: &HashSet<&str>) -> bool {
    FALLBACK_EXPR.captures_in(label).into_iter().any(|found| !is_safe_fallback(found.group(1), found.group(2), found.group(3), stateful_vars))
}

pub(super) fn is_progress_caption(text: &str) -> bool {
    let cleaned = unwrap_progress_text(text);
    !cleaned.is_empty() && PROGRESS_LABEL.matches(&cleaned)
}

fn has_state_lookup(label: &str, render_params: &HashSet<&str>) -> bool {
    STATE_LOOKUP.captures_in(label).into_iter().any(|found| {
        let key = [found.group(1), found.group(2), found.group(3)].into_iter().find(|part| !part.is_empty()).unwrap_or_default().trim();
        !render_params.contains(key)
    })
}

fn has_constant_text_beside_ternary(label: &str) -> bool {
    let without_ternaries = CHOSEN_TEXT.removed_from(label);
    let mut brace_depth = 0_usize;
    for byte in without_ternaries.bytes() {
        if byte == b'{' {
            brace_depth += 1;
            continue;
        }
        if byte == b'}' {
            brace_depth = brace_depth.saturating_sub(1);
            continue;
        }
        if brace_depth == 0 && !byte.is_ascii_whitespace() {
            return true;
        }
    }
    false
}

fn has_chosen_text(label: &str, stateful_vars: &HashSet<&str>, allows_icon_pair: bool) -> bool {
    CHOSEN_TEXT.captures_in(label).into_iter().any(|found| {
        let (condition, then_branch, else_branch) = (found.group(1).trim(), found.group(2).trim(), found.group(3).trim());
        let is_safe_default = condition == then_branch && is_safe_fallback(condition, "||", else_branch, stateful_vars);
        let is_icon_pair = allows_icon_pair && then_branch.is_empty() && else_branch.is_empty() && has_constant_text_beside_ternary(label);
        !is_safe_default && !is_icon_pair
    })
}

fn formatted_attribute_label(attribute: &super::attributes::Attribute<'_>) -> String {
    if is_vue_binding(attribute.name)
        && let Some(inner) = strip_quotes(attribute.value)
    {
        return format!("{{{inner}}}\n");
    }
    format!("{}\n", attribute.value)
}

impl Button {
    fn opened_by(tag: &Tag, written: &str) -> Option<Self> {
        let attributes = attributes_in(tag.attributes);
        let is_input = is_submit_input(tag.name, &attributes);
        let has_role = |target: &str| {
            attributes.iter().any(|attribute| {
                is_named_attr(attribute.name, "role")
                    && extract_attribute_label(attribute.name, attribute.value).is_some_and(|value| value.split_ascii_whitespace().any(|token| token.eq_ignore_ascii_case(target)))
            })
        };
        let is_combobox = has_role("combobox");
        if !is_button_name(tag.name) && !is_input && !has_role("button") {
            return None;
        }
        let is_visible_attr = |name: &str| VISIBLE_LABEL_ATTRIBUTES.iter().any(|attr| name.eq_ignore_ascii_case(attr)) && (is_input || !is_named_attr(name, "value"));
        let is_a11y_attr = |name: &str| A11Y_LABEL_ATTRIBUTES.iter().any(|attr| name.eq_ignore_ascii_case(attr));
        let label = attributes.iter().filter(|attribute| is_visible_attr(attribute.name)).map(formatted_attribute_label).collect();
        let a11y_label = attributes.iter().filter(|attribute| is_a11y_attr(attribute.name)).map(formatted_attribute_label).collect();
        let has_non_empty_visible_attr = attributes.iter().filter(|attribute| is_visible_attr(attribute.name)).any(|attribute| {
            let trimmed = attribute.value.trim();
            strip_quotes(trimmed).map_or(!trimmed.is_empty(), |inner| !inner.is_empty())
        });
        let attribute_labels = attributes
            .iter()
            .filter(|attribute| is_visible_attr(attribute.name) || is_named_attr(attribute.name, "aria-label"))
            .filter_map(|attribute| extract_attribute_label(attribute.name, attribute.value))
            .collect();
        Some(Self {
            start: tag.range.start,
            label,
            a11y_label,
            has_non_empty_visible_attr,
            attribute_labels,
            inner_text: String::new(),
            tags: written.to_owned(),
            child_tags: String::new(),
            is_whole: tag.shape == Shape::SelfClosing || is_input,
            is_combobox,
        })
    }

    fn carries_a11y_state(&self, stateful_vars: &HashSet<&str>, render_params: &HashSet<&str>) -> bool {
        if self.a11y_label.is_empty() {
            return false;
        }
        if has_progress_label(&self.a11y_label) || has_embedded_progress_literal(&self.a11y_label) || COUNT.matches(&self.a11y_label) || SPINNER_VALUE.matches(&self.a11y_label) {
            return true;
        }
        if self.has_non_empty_visible_attr || !self.inner_text.trim().is_empty() {
            return false;
        }
        uses_stateful_binding(&self.a11y_label, stateful_vars)
            || has_state_lookup(&self.a11y_label, render_params)
            || has_reactive_fallback(&self.a11y_label, stateful_vars)
            || has_chosen_text(&self.a11y_label, stateful_vars, false)
            || STATEFUL_A11Y_EXPR.matches(&self.a11y_label)
    }

    fn carries_state(&self, stateful_vars: &HashSet<&str>, render_params: &HashSet<&str>) -> bool {
        if self.is_combobox {
            return has_progress_label(&self.label)
                || has_embedded_progress_literal(&self.label)
                || has_progress_label(&self.a11y_label)
                || has_embedded_progress_literal(&self.a11y_label)
                || SPINNER.matches(&self.tags)
                || SPINNER_VALUE.matches(&self.label)
                || SPINNER_VALUE.matches(&self.a11y_label);
        }
        has_progress_label(&self.label)
            || uses_stateful_binding(&self.label, stateful_vars)
            || has_state_lookup(&self.label, render_params)
            || has_reactive_fallback(&self.label, stateful_vars)
            || has_chosen_text(&self.label, stateful_vars, !self.child_tags.is_empty())
            || has_stateful_svelte_if(&self.label, &self.child_tags, stateful_vars)
            || [&REACTIVE_EXPR, &COUNT, &SPINNER_VALUE].iter().any(|state| state.matches(&self.label))
            || SPINNER.matches(&self.tags)
            || has_stateful_child_branch(&self.child_tags)
            || self.carries_a11y_state(stateful_vars, render_params)
    }

    fn has_generic_label(&self) -> bool {
        self.attribute_labels.iter().any(|text| GENERIC_LABEL.matches(text)) || extract_inner_label(&self.inner_text).is_some_and(|text| GENERIC_LABEL.matches(text))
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
    let inner = trimmed.strip_prefix("{{").and_then(|rest| rest.strip_suffix("}}")).or_else(|| trimmed.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')))?;
    strip_quotes(inner)
}

fn extract_attribute_label(name: &str, value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if is_vue_binding(name) {
        return strip_quotes(trimmed).and_then(strip_quotes).map(str::to_owned);
    }
    if trimmed.starts_with('{') {
        return extract_braced_literal(trimmed).map(str::to_owned);
    }
    Some(strip_quotes(trimmed).unwrap_or(trimmed).to_owned())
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
        let is_self_closing = tag.shape == Shape::SelfClosing || opened.as_ref().is_some_and(|button| button.is_whole);
        let enclosing = self.open_elements.last().and_then(|element| element.button);
        let button = if opened.is_some() { Some(self.buttons.len()) } else { enclosing };
        self.buttons.extend(opened);
        if is_self_closing {
            return;
        }
        self.open_depths_by_name.entry(tag.name).or_default().push(self.open_elements.len());
        self.open_elements.push(OpenElement { name: tag.name, button });
    }

    fn read_tag(&mut self, tag: &Tag<'text>, written: &str) {
        if let Some(button) = self.innermost_button() {
            button.tags.push_str(written);
            if tag.shape != Shape::Closing {
                button.child_tags.push_str(written);
            }
            button.label.push('\n');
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

pub fn stateful_buttons_with_vars<'text>(text: &'text str, tags: impl IntoIterator<Item = Tag<'text>>, stateful_vars: &HashSet<&str>, render_params: &HashSet<&str>) -> Vec<usize> {
    buttons_in(text, tags).into_iter().filter(|button| button.is_whole && button.carries_state(stateful_vars, render_params)).map(|button| button.start).collect()
}

pub fn generic_buttons<'text>(text: &'text str, tags: impl IntoIterator<Item = Tag<'text>>) -> Vec<usize> {
    buttons_in(text, tags).into_iter().filter(|button| button.is_whole && button.has_generic_label()).map(|button| button.start).collect()
}
