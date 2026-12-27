use super::css_blocks::{css_blocks_in, font_face_ranges, own_body_ranges, own_declaration_ranges, supports_header_ranges};
use super::markup::SkeletonTags;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::ranges_contain_offset;
use std::borrow::Cow;
use std::ops::Range;

const CHANNEL_TOLERANCE: f64 = 1e-6;

static TAILWIND_TRANSITION_ALL: Pattern = Pattern::new(r"(?<![\w-])transition-all\b");
static CSS_TRANSITION_ALL: Pattern = Pattern::new(r#"transition\s*:\s*["'`]?\s*all\b"#);
static TIMED_TRANSITION_ALL: Pattern =
    Pattern::new(r#"(?i)transition\s*:\s*["'`]?\s*all\s+(?:(?:ease(?:-(?:in|out|in-out))?|linear|step-(?:start|end)|steps\([^)]*\)|cubic-bezier\([^)]*\))\s+)?(?:\d|\.\d|var\(|calc\()"#);
static HOVER_SCALE_CLASS: Pattern = Pattern::new(r"(?<![\w-])(?:group-)?hover:scale-(?:\d+(?:\.\d+)?|\[[^\]]+\])");
static LOOPING_PULSE_CLASS: Pattern = Pattern::new(r"(?<![\w-])animate-(?:(?:pulse|ping|bounce)(?![\w-])|\[(?:pulse|ping|bounce)[_\]])");
static INTERACTIVE_PSEUDO: Pattern = Pattern::new(r":(?:hover|focus|focus-visible|focus-within|active)\b");
static GRADIENT_TEXT: Pattern = Pattern::new(r#"(?i)(?<![\w-])bg-clip-text\b|(?:-webkit-)?background-clip\s*:\s*text\b|(?:webkit)?backgroundClip\s*:\s*["'`]text["'`]"#);
static HEAVY_WEIGHT: Pattern = Pattern::new(r#"(?:font-weight|fontWeight)\s*:\s*["'`]?(?:800|900|extrabold|black)\b|(?<![\w-])font-(?:extrabold|black)\b"#);
static TAILWIND_COLORED_SHADOW: Pattern = Pattern::new(r"(?<![\w-])shadow-(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}\b");
static SHADOW_DECL: Pattern = Pattern::new(r#"(?i)(?:box-shadow|text-shadow|boxShadow|textShadow)\s*:\s*["'`]?([^;}"'`]+)"#);
static ZERO_OFFSET_INLINE_SHADOW: Pattern = Pattern::new(r"(?i)drop-shadow\(\s*0(?:px)?\s+0(?:px)?\s+[1-9][^)]*\)|shadow-\[(?:inset_)?0_0_[1-9][^\]]*\]");
static SHADOW_COLOR: Pattern = Pattern::new(concat!(
    r"(?i)rgba?\(([^)]*)\)|#([0-9a-f]{3,8})\b|hsla?\(([^)]*)\)|oklch\(([^)]*)\)|lch\(([^)]*)\)|oklab\(([^)]*)\)|lab\(([^)]*)\)",
    r"|\b(?:red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|magenta|crimson|coral|gold|aqua|turquoise|rebeccapurple|blueviolet|deeppink|hotpink|dodgerblue|royalblue|mediumpurple|slateblue)\b"
));
static OFF_GRID_ARBITRARY_PX: Pattern = Pattern::new(concat!(
    r"(?<![\w-])(?:-?(?:m|mt|mb|ml|mr|mx|my|ms|me|p|pt|pb|pl|pr|px|py|ps|pe|top|bottom|left|right|inset|inset-x|inset-y|translate-x|translate-y)",
    r"|gap|gap-x|gap-y|space-x|space-y|w|h|min-w|min-h|max-w|max-h|size)-\[(\d+(?:\.\d+)?)px\]"
));
static HOVER_SELECTOR: Pattern = Pattern::new(r":hover\b");
static HOVER_SCALE_DECL: Pattern = Pattern::new(r"transform\s*:\s*scale\(\s*1\.0*[1-9]|(?<![\w-])scale\s*:\s*1\.0*[1-9]");
static PULSE_ANIMATION_DECL: Pattern = Pattern::new(r#"(?i)animation(?:-name)?\s*:\s*["'`]?[^;}"']*\b(?:pulse|ping|bounce)\b[^;}"']*"#);
static INFINITE_WORD: Pattern = Pattern::new(r"\binfinite\b");
static ICON_NAME: Pattern = Pattern::new(r"^(?:[Ii]con|svg)$|[-_]icon$|[a-z0-9]Icon$");
static OUT_OF_FLOW_POSITION: Pattern = Pattern::new(r#"position\s*:\s*["'`]?(?:absolute|fixed)\b"#);
static CSS_ICON_NUDGE: Pattern = Pattern::new(r"(?:margin-top|(?<![\w-])top)\s*:\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px|translateY\(\s*-?(?:0?\.\d+|[1-9]\d*(?:\.\d+)?)px");
static CSS_COMMENT: Pattern = Pattern::new(r"/\*[\s\S]*?\*/");

pub(crate) fn is_in_comment(masked: &MaskedText, range: &Range<usize>) -> bool {
    masked.code[range.clone()].bytes().all(|byte| byte.is_ascii_whitespace())
}

fn contains_skeleton(text: &str) -> bool {
    text.as_bytes().windows(8).any(|window| window.eq_ignore_ascii_case(b"skeleton"))
}

fn parse_rgb_channel(token: &str) -> Option<f64> {
    if token.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    if let Some(percent) = token.strip_suffix('%') {
        return percent.parse::<f64>().ok().map(|value| value * 2.55);
    }
    token.parse::<f64>().ok()
}

fn is_neutral_rgb(arguments: &str) -> bool {
    let numbers: Vec<f64> = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty()).filter_map(parse_rgb_channel).collect();
    numbers.len() >= 3 && (numbers[0] - numbers[1]).abs() < CHANNEL_TOLERANCE && (numbers[1] - numbers[2]).abs() < CHANNEL_TOLERANCE
}

fn is_neutral_hex(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    if bytes.len() <= 4 && bytes.len() >= 3 {
        return bytes[0].eq_ignore_ascii_case(&bytes[1]) && bytes[1].eq_ignore_ascii_case(&bytes[2]);
    }
    if bytes.len() >= 6 {
        return bytes[0..2].eq_ignore_ascii_case(&bytes[2..4]) && bytes[2..4].eq_ignore_ascii_case(&bytes[4..6]);
    }
    true
}

fn is_neutral_hsl(arguments: &str) -> bool {
    let mut parts = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty());
    let _hue = parts.next();
    parts.next().and_then(parse_css_component).is_some_and(|saturation| saturation.abs() < CHANNEL_TOLERANCE)
}

fn parse_css_component(token: &str) -> Option<f64> {
    if token.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    token.trim_end_matches('%').parse::<f64>().ok()
}

fn is_neutral_lch(arguments: &str) -> bool {
    let mut parts = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty());
    let _lightness = parts.next();
    parts.next().and_then(parse_css_component).is_some_and(|chroma| chroma.abs() < f64::EPSILON)
}

fn is_neutral_lab(arguments: &str) -> bool {
    let numbers: Vec<f64> = arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty()).filter_map(parse_css_component).collect();
    numbers.len() >= 3 && numbers[1].abs() < f64::EPSILON && numbers[2].abs() < f64::EPSILON
}

fn is_scale_axis_up(part: &str) -> bool {
    let trimmed = part.trim();
    if let Some(percent) = trimmed.strip_suffix('%') {
        return percent.trim().parse::<f64>().is_ok_and(|value| value > 100.0);
    }
    trimmed.parse::<f64>().is_ok_and(|value| value > 1.0)
}

fn is_hover_scale_up(matched: &str) -> bool {
    let Some((_, suffix)) = matched.rsplit_once("scale-") else {
        return false;
    };
    if let Some(arbitrary) = suffix.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        return arbitrary.split(['_', ',', ' ', '\t']).filter(|part| !part.is_empty()).any(is_scale_axis_up);
    }
    suffix.parse::<f64>().is_ok_and(|value| value > 100.0)
}

fn channels_use_var(color_part: &str, channel_count: usize) -> bool {
    let mut parts = color_part.split([' ', '\t', ',']).filter(|part| !part.is_empty());
    let mut seen = 0_usize;
    for part in parts.by_ref().take(channel_count) {
        seen += 1;
        if part.contains("var(") {
            return true;
        }
    }
    seen < channel_count && color_part.contains("var(")
}

fn is_chromatic_color(color: &str) -> bool {
    let lowered = color.to_ascii_lowercase();
    if let Some(hex) = lowered.strip_prefix('#') {
        return !is_neutral_hex(hex);
    }
    let Some(inner) = lowered.find('(').and_then(|open| lowered.rfind(')').map(|close| &lowered[open + 1..close])) else {
        return true;
    };
    let color_part = inner.split('/').next().unwrap_or(inner);
    if lowered.starts_with("hsl") {
        return !channels_use_var(color_part, 2) && !is_neutral_hsl(color_part);
    }
    if lowered.starts_with("oklch") || lowered.starts_with("lch") {
        return !channels_use_var(color_part, 2) && !is_neutral_lch(color_part);
    }
    if lowered.starts_with("oklab") || lowered.starts_with("lab") {
        return !channels_use_var(color_part, 3) && !is_neutral_lab(color_part);
    }
    !channels_use_var(color_part, 3) && !is_neutral_rgb(color_part)
}

fn is_colored_shadow(shadow_text: &str) -> bool {
    let normalized = shadow_text.replace('_', " ");
    SHADOW_COLOR.ranges_in(&normalized).into_iter().any(|range| is_chromatic_color(&normalized[range]))
}

fn split_top_level_commas(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn parse_length_px(token: &str) -> Option<f64> {
    let lowered = token.to_ascii_lowercase();
    if lowered == "0" {
        return Some(0.0);
    }
    for unit in ["px", "rem", "em"] {
        if let Some(number) = lowered.strip_suffix(unit) {
            return number.parse::<f64>().ok();
        }
    }
    None
}

fn strip_parenthesized(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut depth = 0_usize;
    for ch in text.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                output.push(' ');
            }
            _ if depth == 0 => output.push(ch),
            _ => {}
        }
    }
    output
}

fn is_zero_offset_colored_layer(layer: &str) -> bool {
    let outside_parens = strip_parenthesized(layer);
    let lengths: Vec<f64> = outside_parens.split_whitespace().filter_map(parse_length_px).collect();
    let has_zero_offset_blur = lengths.len() >= 3 && lengths[0].abs() < f64::EPSILON && lengths[1].abs() < f64::EPSILON && lengths[2] > 0.0;
    has_zero_offset_blur && is_colored_shadow(layer)
}

fn colored_glow_offsets(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for range in SHADOW_DECL.ranges_in(masked.text) {
        if is_in_comment(masked, &range) {
            continue;
        }
        let Some((_, value)) = masked.text[range.clone()].split_once(':') else {
            continue;
        };
        let cleaned = value.trim().trim_matches(['"', '\'', '`']);
        if split_top_level_commas(cleaned).into_iter().any(is_zero_offset_colored_layer) {
            offsets.push(range.start);
        }
    }
    for range in ZERO_OFFSET_INLINE_SHADOW.ranges_in(masked.text) {
        if !is_in_comment(masked, &range) && is_colored_shadow(&masked.text[range.clone()]) {
            offsets.push(range.start);
        }
    }
    offsets
}

fn off_grid_pixel_offsets(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    for range in OFF_GRID_ARBITRARY_PX.ranges_in(masked.text) {
        if is_in_comment(masked, &range) {
            continue;
        }
        let matched = &masked.text[range.clone()];
        let Some(bracket_start) = matched.find('[') else {
            continue;
        };
        let Some(px_text) = matched[bracket_start + 1..].strip_suffix("px]") else {
            continue;
        };
        if let Ok(pixels) = px_text.parse::<f64>()
            && pixels > 2.0
            && (pixels % 4.0).abs() > f64::EPSILON
        {
            offsets.push(range.start);
        }
    }
    offsets
}

fn strip_pattern<'text>(text: Cow<'text, str>, pattern: &Pattern, needle: &str) -> Cow<'text, str> {
    if !text.contains(needle) {
        return text;
    }
    let mut output = String::with_capacity(text.len());
    let mut cursor = 0;
    for range in pattern.ranges_in(&text) {
        output.push_str(&text[cursor..range.start]);
        output.push(' ');
        cursor = range.end;
    }
    output.push_str(&text[cursor..]);
    Cow::Owned(output)
}

fn selector_subject_names_static_icon(selector: &str) -> bool {
    let cleaned = strip_pattern(Cow::Borrowed(selector), &CSS_COMMENT, "/*");
    cleaned.split(',').any(|complex| {
        if INTERACTIVE_PSEUDO.matches(complex) {
            return false;
        }
        let subject = complex.trim().split(|ch: char| ch.is_whitespace() || ">+~".contains(ch)).next_back().unwrap_or("");
        subject.split(['.', '#']).filter(|part| !part.is_empty()).any(|part| {
            let ident = part.split([':', '[']).next().unwrap_or("");
            ICON_NAME.matches(ident)
        })
    })
}

fn uncommented_offsets(masked: &MaskedText, pattern: &Pattern, body: &str, body_offset: usize) -> Vec<usize> {
    pattern.ranges_in(body).into_iter().filter(|found| !is_in_comment(masked, &(body_offset + found.start..body_offset + found.end))).map(|found| body_offset + found.start).collect()
}

fn at_rule_kind(selector: &str) -> Option<&str> {
    let trimmed = selector.trim_start();
    if !trimmed.starts_with('@') {
        return None;
    }
    let end = trimmed[1..].bytes().position(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-')).map_or(trimmed.len(), |offset| offset + 1);
    Some(&trimmed[1..end])
}

fn is_transparent_at_rule(selector: &str) -> bool {
    at_rule_kind(selector).is_some_and(|name| ["media", "supports", "container", "layer", "scope", "starting-style", "document"].iter().any(|allowed| name.eq_ignore_ascii_case(allowed)))
}

fn is_keyframes_rule(selector: &str) -> bool {
    at_rule_kind(selector).is_some_and(|name| name.eq_ignore_ascii_case("keyframes") || name.eq_ignore_ascii_case("-webkit-keyframes"))
}

fn selector_extends_parent_subject(selector: &str) -> bool {
    let cleaned = strip_pattern(Cow::Borrowed(selector), &CSS_COMMENT, "/*");
    cleaned.split(',').any(|complex| {
        if INTERACTIVE_PSEUDO.matches(complex) {
            return false;
        }
        let subject = complex.trim().split(|ch: char| ch.is_whitespace() || ">+~".contains(ch)).next_back().unwrap_or("");
        subject.strip_prefix('&').is_some_and(|after| after.is_empty() || after.starts_with(['.', ':', '[', '#']) || after.starts_with("--"))
    })
}

fn css_icon_nudge_offsets(masked: &MaskedText, is_static_icon: bool, is_out_of_flow: bool, own_ranges: &[Range<usize>]) -> Vec<usize> {
    if !is_static_icon {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    for slice in own_ranges {
        let body = &masked.text[slice.clone()];
        offsets.extend(
            CSS_ICON_NUDGE
                .ranges_in(body)
                .into_iter()
                .filter(|nudge| !is_in_comment(masked, &(slice.start + nudge.start..slice.start + nudge.end)))
                .filter(|nudge| !(is_out_of_flow && body[nudge.clone()].starts_with("top")))
                .map(|nudge| slice.start + nudge.start),
        );
    }
    offsets
}

struct BlockState {
    is_hover: bool,
    is_static_icon: bool,
    is_out_of_flow: bool,
    is_skeleton: bool,
    has_infinite: bool,
    is_transparent_at_rule: bool,
    extends_parent: bool,
    has_rule_ancestor: bool,
}

fn propagate_block_states(blocks: &[super::css_blocks::CssBlock], states: &mut [BlockState]) {
    for index in (0..blocks.len()).rev() {
        let Some(parent_index) = blocks[index].parent else {
            continue;
        };
        if !states[index].is_transparent_at_rule || !states[parent_index].has_rule_ancestor {
            continue;
        }
        if states[index].has_infinite {
            states[parent_index].has_infinite = true;
        }
        if states[index].is_out_of_flow {
            states[parent_index].is_out_of_flow = true;
        }
    }
    for index in 0..blocks.len() {
        let Some(parent_index) = blocks[index].parent else {
            continue;
        };
        if (states[index].is_transparent_at_rule || states[index].extends_parent) && states[parent_index].is_out_of_flow {
            states[index].is_out_of_flow = true;
        }
    }
}

fn build_block_states(masked: &MaskedText, blocks: &[super::css_blocks::CssBlock], own_bodies: &[Vec<Range<usize>>]) -> Vec<BlockState> {
    let mut states: Vec<BlockState> = Vec::with_capacity(blocks.len());
    for (index, block) in blocks.iter().enumerate() {
        let selector = &masked.text[block.selector.clone()];
        let is_keyframes = is_keyframes_rule(selector);
        let is_transparent = is_transparent_at_rule(selector);
        let extends_parent = !is_keyframes && !is_transparent && selector_extends_parent_subject(selector);
        let parent = block.parent.map(|parent_index| &states[parent_index]);
        let own_ranges = &own_bodies[index];
        let decl_ranges = own_declaration_ranges(block);
        let has_own_out_of_flow = own_ranges.iter().any(|slice| {
            let body = &masked.text[slice.clone()];
            OUT_OF_FLOW_POSITION.ranges_in(body).into_iter().any(|pos| !is_in_comment(masked, &(slice.start + pos.start..slice.start + pos.end)))
        });
        let has_own_infinite = own_ranges.iter().any(|slice| INFINITE_WORD.matches(&masked.text[slice.clone()]));
        let has_own_skeleton = contains_skeleton(selector) || decl_ranges.iter().any(|slice| contains_skeleton(&masked.text[slice.clone()]));
        let is_hover = !is_keyframes && (parent.is_some_and(|outer| outer.is_hover) || HOVER_SELECTOR.matches(selector));
        let is_static_icon = !is_keyframes
            && (if is_transparent {
                parent.is_some_and(|outer| outer.is_static_icon)
            } else {
                selector_subject_names_static_icon(selector) || (parent.is_some_and(|outer| outer.is_static_icon) && extends_parent)
            });
        let is_out_of_flow = has_own_out_of_flow || ((is_transparent || extends_parent) && parent.is_some_and(|outer| outer.is_out_of_flow));
        let is_skeleton = !is_keyframes && (has_own_skeleton || parent.is_some_and(|outer| outer.is_skeleton));
        let has_infinite = has_own_infinite || (is_transparent && parent.is_some_and(|outer| outer.has_infinite));
        let has_rule_ancestor = (!is_transparent && !is_keyframes) || parent.is_some_and(|outer| outer.has_rule_ancestor);
        states.push(BlockState { is_hover, is_static_icon, is_out_of_flow, is_skeleton, has_infinite, is_transparent_at_rule: is_transparent, extends_parent, has_rule_ancestor });
    }
    propagate_block_states(blocks, &mut states);
    states
}

fn css_block_slop_in(masked: &MaskedText) -> Vec<usize> {
    if !matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let blocks = css_blocks_in(&masked.code);
    let own_bodies: Vec<Vec<Range<usize>>> = blocks.iter().map(own_body_ranges).collect();
    let states = build_block_states(masked, &blocks, &own_bodies);
    let mut offsets = Vec::new();
    for (index, state) in states.iter().enumerate() {
        let own_ranges = &own_bodies[index];
        if own_ranges.is_empty() {
            continue;
        }
        for slice in own_ranges {
            let body = &masked.text[slice.clone()];
            if state.is_hover {
                offsets.extend(uncommented_offsets(masked, &HOVER_SCALE_DECL, body, slice.start));
            }
            if state.has_infinite && !state.is_skeleton {
                offsets.extend(uncommented_offsets(masked, &PULSE_ANIMATION_DECL, body, slice.start));
            }
        }
        offsets.extend(css_icon_nudge_offsets(masked, state.is_static_icon, state.is_out_of_flow, own_ranges));
    }
    offsets
}

fn looping_pulse_class_offsets(masked: &MaskedText, skeletons: &SkeletonTags<'_>) -> Vec<usize> {
    let matches = LOOPING_PULSE_CLASS.ranges_in(masked.text);
    if matches.is_empty() {
        return Vec::new();
    }
    let mut offsets = Vec::new();
    for range in matches {
        if is_in_comment(masked, &range) {
            continue;
        }
        let is_pulse = masked.text[range.clone()].contains("pulse");
        if is_pulse && skeletons.is_skeleton_pulse(&range) {
            continue;
        }
        let window_start = masked.text.floor_char_boundary(range.start.saturating_sub(256));
        let window_end = masked.text.ceil_char_boundary((range.end + 256).min(masked.text.len()));
        if !contains_skeleton(&masked.text[window_start..window_end]) {
            offsets.push(range.start);
        }
    }
    offsets
}

fn inline_pulse_decl_offsets(masked: &MaskedText, skeletons: &SkeletonTags) -> Vec<usize> {
    if matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    PULSE_ANIMATION_DECL
        .ranges_in(masked.text)
        .into_iter()
        .filter(|range| {
            let matched = &masked.text[range.clone()];
            let is_empty_pulse = matched.to_ascii_lowercase().contains("pulse") && skeletons.is_skeleton_pulse(range);
            !is_in_comment(masked, range) && INFINITE_WORD.matches(matched) && !contains_skeleton(matched) && !is_empty_pulse
        })
        .map(|range| range.start)
        .collect()
}

pub fn style_slop_in(masked: &MaskedText) -> Vec<usize> {
    let mut offsets = Vec::new();
    let transition_pattern = if masked.language == Language::TypeScript { &TIMED_TRANSITION_ALL } else { &CSS_TRANSITION_ALL };
    for pattern in [&TAILWIND_TRANSITION_ALL, transition_pattern, &TAILWIND_COLORED_SHADOW] {
        offsets.extend(pattern.ranges_in(masked.text).into_iter().filter(|range| !is_in_comment(masked, range)).map(|range| range.start));
    }
    offsets.extend(HOVER_SCALE_CLASS.ranges_in(masked.text).into_iter().filter(|range| !is_in_comment(masked, range) && is_hover_scale_up(&masked.text[range.clone()])).map(|range| range.start));
    let supports_headers = supports_header_ranges(masked);
    offsets.extend(GRADIENT_TEXT.ranges_in(masked.text).into_iter().filter(|range| !is_in_comment(masked, range) && !ranges_contain_offset(&supports_headers, range.start)).map(|range| range.start));
    let font_faces = font_face_ranges(masked);
    offsets.extend(HEAVY_WEIGHT.ranges_in(masked.text).into_iter().filter(|range| !is_in_comment(masked, range) && !ranges_contain_offset(&font_faces, range.start)).map(|range| range.start));
    let has_pulse_text = masked.text.contains("pulse") || masked.text.contains("PULSE") || masked.text.contains("ping") || masked.text.contains("bounce");
    let skeletons = if has_pulse_text && !matches!(masked.language, Language::Css | Language::NestedCss | Language::TypeScript) { SkeletonTags::of(masked.text) } else { SkeletonTags::empty() };
    offsets.extend(looping_pulse_class_offsets(masked, &skeletons));
    offsets.extend(inline_pulse_decl_offsets(masked, &skeletons));
    offsets.extend(colored_glow_offsets(masked));
    offsets.extend(off_grid_pixel_offsets(masked));
    offsets.extend(css_block_slop_in(masked));
    offsets.sort_unstable();
    offsets.dedup();
    offsets
}
