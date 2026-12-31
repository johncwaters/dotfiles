use super::css_blocks::{css_blocks_in, font_face_ranges, own_body_ranges, own_declaration_ranges, supports_header_ranges};
use super::markup::SkeletonTags;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::masked::MaskedText;
use crate::text::ranges_contain_offset;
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
pub(crate) struct StyleHit {
    pub offset: usize,
    pub tell: &'static str,
}

pub(crate) fn is_in_comment(masked: &MaskedText, range: &Range<usize>) -> bool {
    masked.code[range.clone()].bytes().all(|byte| byte.is_ascii_whitespace())
}

fn contains_skeleton(text: &str) -> bool {
    text.as_bytes().windows(8).any(|window| window.eq_ignore_ascii_case(b"skeleton"))
}

fn color_parts(arguments: &str) -> impl Iterator<Item = &str> {
    arguments.split([' ', '\t', ',', '/']).filter(|part| !part.is_empty())
}

fn parse_rgb_channel(token: &str) -> Option<f64> {
    if token.eq_ignore_ascii_case("none") {
        return Some(0.0);
    }
    token.strip_suffix('%').map_or_else(|| token.parse::<f64>().ok(), |percent| percent.parse::<f64>().ok().map(|value| value * 2.55))
}

fn is_neutral_rgb(arguments: &str) -> bool {
    let numbers: Vec<f64> = color_parts(arguments).filter_map(parse_rgb_channel).collect();
    numbers.len() >= 3 && (numbers[0] - numbers[1]).abs() < CHANNEL_TOLERANCE && (numbers[1] - numbers[2]).abs() < CHANNEL_TOLERANCE
}

fn is_neutral_hex(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    match bytes.len() {
        3 | 4 => bytes[0].eq_ignore_ascii_case(&bytes[1]) && bytes[1].eq_ignore_ascii_case(&bytes[2]),
        6.. => bytes[0..2].eq_ignore_ascii_case(&bytes[2..4]) && bytes[2..4].eq_ignore_ascii_case(&bytes[4..6]),
        _ => true,
    }
}

fn parse_css_component(token: &str) -> Option<f64> {
    if token.eq_ignore_ascii_case("none") { Some(0.0) } else { token.trim_end_matches('%').parse::<f64>().ok() }
}

fn is_neutral_hsl(arguments: &str) -> bool {
    color_parts(arguments).nth(1).and_then(parse_css_component).is_some_and(|saturation| saturation.abs() < CHANNEL_TOLERANCE)
}

fn is_neutral_lch(arguments: &str) -> bool {
    color_parts(arguments).nth(1).and_then(parse_css_component).is_some_and(|chroma| chroma.abs() < f64::EPSILON)
}

fn is_neutral_lab(arguments: &str) -> bool {
    let numbers: Vec<f64> = color_parts(arguments).filter_map(parse_css_component).collect();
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

fn static_subjects(selector: &str) -> impl Iterator<Item = &str> {
    selector.split(',').filter(|complex| !INTERACTIVE_PSEUDO.matches(complex)).map(|complex| complex.trim().split(|ch: char| ch.is_whitespace() || ">+~".contains(ch)).next_back().unwrap_or(""))
}

fn icon_subject_flags(selector: &str) -> (bool, bool) {
    let parts = static_subjects(selector)
        .flat_map(|subject| subject.split(['.', '#']).enumerate())
        .filter(|(_, part)| !part.is_empty())
        .map(|(index, part)| (index, part.split([':', '[']).next().unwrap_or("")))
        .filter(|(_, ident)| ICON_NAME.matches(ident));
    let (mut has_icon, mut has_non_svg) = (false, false);
    for (index, ident) in parts {
        has_icon = true;
        has_non_svg |= !(index == 0 && ident.eq_ignore_ascii_case("svg"));
    }
    (has_icon, has_icon && !has_non_svg)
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
    static_subjects(selector).any(|subject| subject.strip_prefix('&').is_some_and(|after| after.is_empty() || after.starts_with(['.', ':', '[', '#']) || after.starts_with("--")))
}

fn css_icon_nudge_offsets(masked: &MaskedText, state: &BlockState, own_ranges: &[Range<usize>]) -> Vec<usize> {
    if !state.is_static_icon || (state.is_svg_only_icon && state.is_svg_chart_box) {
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
                .filter(|nudge| !(state.is_out_of_flow && body[nudge.clone()].starts_with("top")))
                .map(|nudge| slice.start + nudge.start),
        );
    }
    offsets
}

struct BlockState {
    is_hover: bool,
    is_static_icon: bool,
    is_svg_only_icon: bool,
    is_svg_chart_box: bool,
    inherits_svg_chart_box: bool,
    is_out_of_flow: bool,
    is_skeleton: bool,
    has_infinite: bool,
    is_transparent_at_rule: bool,
    extends_parent: bool,
    has_rule_ancestor: bool,
}

fn propagate_block_states(blocks: &[super::css_blocks::CssBlock], states: &mut [BlockState]) {
    for index in (0..blocks.len()).rev() {
        let Some(parent_index) = blocks[index].parent else { continue };
        if !states[index].is_transparent_at_rule || !states[parent_index].has_rule_ancestor {
            continue;
        }
        states[parent_index].has_infinite |= states[index].has_infinite;
        states[parent_index].is_out_of_flow |= states[index].is_out_of_flow;
        states[parent_index].is_svg_chart_box |= states[index].is_svg_chart_box;
    }
    for index in 0..blocks.len() {
        let Some(parent_index) = blocks[index].parent else { continue };
        if states[index].is_transparent_at_rule || states[index].extends_parent {
            states[index].is_out_of_flow |= states[parent_index].is_out_of_flow;
        }
        if states[index].inherits_svg_chart_box {
            states[index].is_svg_chart_box |= states[parent_index].is_svg_chart_box;
        }
    }
}

fn has_uncommented(masked: &MaskedText, own_ranges: &[Range<usize>], pattern: &Pattern) -> bool {
    own_ranges.iter().any(|slice| pattern.ranges_in(&masked.text[slice.clone()]).into_iter().any(|hit| !is_in_comment(masked, &(slice.start + hit.start..slice.start + hit.end))))
}

fn is_svg_chart_decl(declaration: &str) -> bool {
    let Some((property, raw_value)) = declaration.split_once(':') else { return false };
    let (property, value) = (property.trim(), raw_value.split('!').next().unwrap_or("").trim());
    (property.eq_ignore_ascii_case("display") && value.split_whitespace().next().is_some_and(|first| first.eq_ignore_ascii_case("block")))
        || (property.eq_ignore_ascii_case("width") && value == "100%")
}

fn has_svg_chart_declaration(masked: &MaskedText, decl_ranges: &[Range<usize>]) -> bool {
    decl_ranges.iter().any(|slice| strip_parenthesized(&masked.code[slice.clone()]).split(';').any(is_svg_chart_decl))
}

fn build_block_states(masked: &MaskedText, blocks: &[super::css_blocks::CssBlock], own_bodies: &[Vec<Range<usize>>]) -> Vec<BlockState> {
    let mut states: Vec<BlockState> = Vec::with_capacity(blocks.len());
    for (index, block) in blocks.iter().enumerate() {
        let (selector, code_selector) = (&masked.text[block.selector.clone()], &masked.code[block.selector.clone()]);
        let is_keyframes = is_keyframes_rule(code_selector);
        let is_transparent = is_transparent_at_rule(code_selector);
        let extends_parent = !is_keyframes && !is_transparent && selector_extends_parent_subject(code_selector);
        let parent = block.parent.map(|parent_index| &states[parent_index]);
        let own_ranges = &own_bodies[index];
        let decl_ranges = own_declaration_ranges(block);
        let has_own_out_of_flow = has_uncommented(masked, own_ranges, &OUT_OF_FLOW_POSITION);
        let has_own_svg_chart = has_svg_chart_declaration(masked, &decl_ranges);
        let has_own_infinite = own_ranges.iter().any(|slice| INFINITE_WORD.matches(&masked.text[slice.clone()]));
        let has_own_skeleton = contains_skeleton(selector) || decl_ranges.iter().any(|slice| contains_skeleton(&masked.text[slice.clone()]));
        let is_hover = !is_keyframes && (parent.is_some_and(|outer| outer.is_hover) || HOVER_SELECTOR.matches(code_selector));
        let (own_icon, own_svg_only) = icon_subject_flags(code_selector);
        let inherited_icon = parent.is_some_and(|outer| outer.is_static_icon);
        let inherited_svg_only = parent.is_some_and(|outer| outer.is_svg_only_icon);
        let is_static_icon = !is_keyframes && ((is_transparent && inherited_icon) || (!is_transparent && (own_icon || (inherited_icon && extends_parent))));
        let extends_non_svg_icon = extends_parent && inherited_icon && !inherited_svg_only;
        let is_svg_only_icon =
            !is_keyframes && !extends_non_svg_icon && ((is_transparent && inherited_svg_only) || (!is_transparent && (own_svg_only || (!own_icon && inherited_svg_only && extends_parent))));
        let inherits_svg_chart_box = is_transparent || (extends_parent && !own_icon);
        let is_out_of_flow = has_own_out_of_flow || ((is_transparent || extends_parent) && parent.is_some_and(|outer| outer.is_out_of_flow));
        let is_svg_chart_box = has_own_svg_chart || (inherits_svg_chart_box && parent.is_some_and(|outer| outer.is_svg_chart_box));
        let is_skeleton = !is_keyframes && (has_own_skeleton || parent.is_some_and(|outer| outer.is_skeleton));
        let has_infinite = has_own_infinite || (is_transparent && parent.is_some_and(|outer| outer.has_infinite));
        let has_rule_ancestor = (!is_transparent && !is_keyframes) || parent.is_some_and(|outer| outer.has_rule_ancestor);
        states.push(BlockState {
            is_hover,
            is_static_icon,
            is_svg_only_icon,
            is_svg_chart_box,
            inherits_svg_chart_box,
            is_out_of_flow,
            is_skeleton,
            has_infinite,
            is_transparent_at_rule: is_transparent,
            extends_parent,
            has_rule_ancestor,
        });
    }
    propagate_block_states(blocks, &mut states);
    states
}

fn push_hits(hits: &mut Vec<StyleHit>, offsets: impl IntoIterator<Item = usize>, tell: &'static str) {
    hits.extend(offsets.into_iter().map(|offset| StyleHit { offset, tell }));
}

fn css_block_slop_in(masked: &MaskedText) -> Vec<StyleHit> {
    if !matches!(masked.language, Language::Css | Language::NestedCss) {
        return Vec::new();
    }
    let blocks = css_blocks_in(&masked.code);
    let own_bodies: Vec<Vec<Range<usize>>> = blocks.iter().map(own_body_ranges).collect();
    let states = build_block_states(masked, &blocks, &own_bodies);
    let mut hits = Vec::new();
    for (index, state) in states.iter().enumerate() {
        let own_ranges = &own_bodies[index];
        if own_ranges.is_empty() {
            continue;
        }
        for slice in own_ranges {
            let body = &masked.text[slice.clone()];
            if state.is_hover {
                push_hits(&mut hits, uncommented_offsets(masked, &HOVER_SCALE_DECL, body, slice.start), "hover scale");
            }
            if state.has_infinite && !state.is_skeleton {
                push_hits(&mut hits, uncommented_offsets(masked, &PULSE_ANIMATION_DECL, body, slice.start), "looping pulse");
            }
        }
        push_hits(&mut hits, css_icon_nudge_offsets(masked, state, own_ranges), "pixel-nudged icon");
    }
    hits
}

fn looping_pulse_class_offsets(masked: &MaskedText, skeletons: &SkeletonTags<'_>) -> Vec<usize> {
    LOOPING_PULSE_CLASS
        .ranges_in(masked.text)
        .into_iter()
        .filter(|range| {
            let window_start = masked.text.floor_char_boundary(range.start.saturating_sub(256));
            let window_end = masked.text.ceil_char_boundary((range.end + 256).min(masked.text.len()));
            !is_in_comment(masked, range) && !(masked.text[range.clone()].contains("pulse") && skeletons.is_skeleton_pulse(range)) && !contains_skeleton(&masked.text[window_start..window_end])
        })
        .map(|range| range.start)
        .collect()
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

fn push_filtered(hits: &mut Vec<StyleHit>, masked: &MaskedText, pattern: &Pattern, tell: &'static str, keep: impl Fn(&Range<usize>) -> bool) {
    push_hits(hits, pattern.ranges_in(masked.text).into_iter().filter(|range| !is_in_comment(masked, range) && keep(range)).map(|range| range.start), tell);
}

pub(crate) fn style_slop_hits(masked: &MaskedText) -> Vec<StyleHit> {
    let mut hits = Vec::new();
    let transition_pattern = if masked.language == Language::TypeScript { &TIMED_TRANSITION_ALL } else { &CSS_TRANSITION_ALL };
    for (pattern, tell) in [(&TAILWIND_TRANSITION_ALL, "transition-all"), (transition_pattern, "transition-all"), (&TAILWIND_COLORED_SHADOW, "colored glow")] {
        push_filtered(&mut hits, masked, pattern, tell, |_| true);
    }
    push_filtered(&mut hits, masked, &HOVER_SCALE_CLASS, "hover scale", |range| is_hover_scale_up(&masked.text[range.clone()]));
    let supports_headers = supports_header_ranges(masked);
    push_filtered(&mut hits, masked, &GRADIENT_TEXT, "gradient text", |range| !ranges_contain_offset(&supports_headers, range.start));
    let font_faces = font_face_ranges(masked);
    push_filtered(&mut hits, masked, &HEAVY_WEIGHT, "heavy font weight", |range| !ranges_contain_offset(&font_faces, range.start));
    let has_pulse_text = masked.text.contains("pulse") || masked.text.contains("PULSE") || masked.text.contains("ping") || masked.text.contains("bounce");
    let skeletons = if has_pulse_text && !matches!(masked.language, Language::Css | Language::NestedCss | Language::TypeScript) { SkeletonTags::of(masked.text) } else { SkeletonTags::empty() };
    push_hits(&mut hits, looping_pulse_class_offsets(masked, &skeletons), "looping pulse");
    push_hits(&mut hits, inline_pulse_decl_offsets(masked, &skeletons), "looping pulse");
    push_hits(&mut hits, colored_glow_offsets(masked), "colored glow");
    push_hits(&mut hits, off_grid_pixel_offsets(masked), "off-grid pixel spacing");
    hits.extend(css_block_slop_in(masked));
    hits.sort_unstable_by_key(|hit| (hit.offset, hit.tell));
    hits.dedup_by_key(|hit| hit.offset);
    hits
}
