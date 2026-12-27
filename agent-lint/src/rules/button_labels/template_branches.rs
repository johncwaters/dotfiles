use super::buttons::{PLAIN_PROP_LHS, SINGLE_INTERPOLATION, has_progress_label, is_bool_state_name};
use crate::pattern::Pattern;
use std::collections::HashSet;

static SVELTE_SLOT_CONDITION: Pattern = Pattern::new(r"^\$\$slots(?:\.[A-Za-z_$][\w$]*)?$");
static VUE_SLOT_IF: Pattern = Pattern::new(r#"(?i)^<slot\b[^>]*\bv-if\s*=\s*['"]\s*\$slots(?:\.[A-Za-z_$][\w$]*)?\s*['"][^>]*>$"#);
static VUE_PLAIN_ELSE: Pattern = Pattern::new(r"(?i)\bv-else(?:\s|>|/)");
static VUE_ELSE_IF: Pattern = Pattern::new(r"(?i)\bv-else-if\s*=");
static CHILD_BRANCH_DIRECTIVE: Pattern = Pattern::new(r"(?i)\b(?:v-if|v-else)\s*=");

fn is_single_balanced(text: &str, open: u8, close: u8) -> bool {
    let (bytes, mut depth, mut quote) = (text.as_bytes(), 0_usize, None);
    if bytes.first() != Some(&open) || bytes.last() != Some(&close) {
        return false;
    }
    for (index, &byte) in bytes.iter().enumerate() {
        if let Some(active) = quote {
            quote = (byte != active || bytes.get(index.wrapping_sub(1)) == Some(&b'\\')).then_some(active);
            continue;
        }
        if matches!(byte, b'"' | b'\'' | b'`') {
            quote = Some(byte);
            continue;
        }
        depth = depth + usize::from(byte == open) - usize::from(byte == close);
        if depth == 0 {
            return index + 1 == bytes.len();
        }
    }
    false
}

fn is_safe_svelte_else(else_branch: &str, stateful_vars: &HashSet<&str>) -> bool {
    let trimmed = else_branch.trim();
    if trimmed.is_empty() || (!trimmed.contains('{') && !has_progress_label(trimmed)) {
        return true;
    }
    !has_progress_label(trimmed) && SINGLE_INTERPOLATION.captures_in(trimmed).into_iter().next().is_some_and(|found| !stateful_vars.contains(found.group(1)) && !is_bool_state_name(found.group(1)))
}

fn is_safe_svelte_children_if(condition: &str, then_branch: &str, else_branch: Option<&str>, child_tags: &str, stateful_vars: &HashSet<&str>) -> bool {
    let cond = condition.trim();
    let is_slot_check = SVELTE_SLOT_CONDITION.matches(cond);
    let is_plain_prop = PLAIN_PROP_LHS.matches(cond) && !stateful_vars.contains(cond.split(['.', '?']).next().unwrap_or(cond)) && !is_bool_state_name(cond);
    let then_trimmed = then_branch.trim();
    let renders_condition = is_single_balanced(then_trimmed, b'{', b'}')
        && then_trimmed
            .strip_prefix("{@render")
            .and_then(|rest| rest.strip_suffix('}'))
            .and_then(|expr| expr.trim().strip_prefix(cond))
            .map(|after| after.trim().strip_prefix("?.").unwrap_or(after.trim()))
            .is_some_and(|args| is_single_balanced(args, b'(', b')'));
    let renders_slot = then_trimmed.is_empty() && child_tags.contains("<slot") && (is_slot_check || cond.contains("slot") || cond.contains("children"));
    (is_slot_check || is_plain_prop) && (renders_condition || renders_slot) && else_branch.is_none_or(|branch| is_safe_svelte_else(branch, stateful_vars))
}

pub(super) fn has_stateful_svelte_if(label: &str, child_tags: &str, stateful_vars: &HashSet<&str>) -> bool {
    let mut rest = label;
    while let Some(start) = rest.find("{#if") {
        let after_open = &rest[start + 4..];
        let Some(cond_end) = after_open.find('}') else {
            return true;
        };
        let condition = &after_open[..cond_end];
        let after_cond = &after_open[cond_end + 1..];
        let Some(close_pos) = after_cond.find("{/if}") else {
            return true;
        };
        let body = &after_cond[..close_pos];
        if body.contains("{#if") || body.contains("{:else if") {
            return true;
        }
        let (then_branch, else_branch) = match body.split_once("{:else}") {
            Some((then_part, else_part)) => (then_part, Some(else_part)),
            None => (body, None),
        };
        if !is_safe_svelte_children_if(condition, then_branch, else_branch, child_tags, stateful_vars) {
            return true;
        }
        rest = &after_cond[close_pos + 5..];
    }
    false
}

pub(super) fn has_stateful_child_branch(child_tags: &str) -> bool {
    if !CHILD_BRANCH_DIRECTIVE.matches(child_tags) {
        return false;
    }
    if VUE_ELSE_IF.matches(child_tags) {
        return true;
    }
    let mut has_slot_if = false;
    for tag in super::markup_tags::tags_in(child_tags) {
        let written = &child_tags[tag.range.clone()];
        if !CHILD_BRANCH_DIRECTIVE.matches(written) {
            continue;
        }
        if VUE_SLOT_IF.matches(written) {
            has_slot_if = true;
            continue;
        }
        if VUE_PLAIN_ELSE.matches(written) && has_slot_if {
            continue;
        }
        return true;
    }
    !has_slot_if
}
