use super::directives::conditional_markup;
use crate::language::Language;
use crate::pattern::Pattern;
use crate::source::comments::{Commented, Run};
use crate::text::{ceil_boundary, floor_boundary};

const MAX_LINE_WINDOW_BYTES: usize = 700;

static PINNED_VERSION: Pattern = Pattern::new(r"^#[ \t]*(?:frozen: |tag=|pin@|ratchet:\S+@)?v?\d[\w.+-]*$");
static PINNED_HASH: Pattern = Pattern::new(r#"\b[0-9a-f]{40,64}["']?[ \t]+$"#);
static MAKE_TARGET: Pattern = Pattern::new(r"^[\w.%/ -]+:[^#]*$");
static RECIPE: Pattern = Pattern::new(r"^\n(?:\[[^\]\n]+\]\n){0,8}@?[A-Za-z_][\w-]*(?:[ \t]+[^:\n]*)?:(?:[^=]|$)");
static HELP_KEYWORD: Pattern =
    Pattern::new(r"(?i)^\.(?:SYNOPSIS|DESCRIPTION|PARAMETER|EXAMPLE|INPUTS|OUTPUTS|NOTES|LINK|COMPONENT|ROLE|FUNCTIONALITY|FORWARDHELP\w+|REMOTEHELPRUNSPACE|EXTERNALHELP)\b");

fn line_before<'text>(commented: &Commented<'text>, run: &Run) -> &'text str {
    let before = commented.before(run);
    let near = &before[ceil_boundary(before, before.len().saturating_sub(MAX_LINE_WINDOW_BYTES))..];
    near.rsplit('\n').next().unwrap_or(near)
}

fn just_after<'text>(commented: &Commented<'text>, run: &Run) -> &'text str {
    let after = commented.after(run);
    &after[..floor_boundary(after, MAX_LINE_WINDOW_BYTES)]
}

fn only_first(run: &Run, is_read: bool) -> Vec<bool> {
    (0..run.lines.len()).map(|index| index == 0 && is_read).collect()
}

pub fn lines_read_in_place(commented: &Commented, run: &Run) -> Vec<bool> {
    let first_line = run.lines.first().map_or("", |line| line.text);
    match commented.language {
        Language::Yaml => only_first(run, PINNED_VERSION.matches(first_line) && PINNED_HASH.matches(line_before(commented, run))),
        Language::Makefile => only_first(run, first_line.starts_with("##") && MAKE_TARGET.matches(line_before(commented, run))),
        Language::Justfile => {
            let is_listed = RECIPE.matches(just_after(commented, run));
            (1..=run.lines.len()).map(|number| is_listed && number == run.lines.len()).collect()
        }
        Language::Markup | Language::Astro => conditional_markup(&run.lines.iter().map(|line| line.text).collect::<Vec<_>>()),
        Language::PowerShell => vec![run.lines.iter().any(|line| HELP_KEYWORD.matches(line.text)); run.lines.len()],
        _ => vec![false; run.lines.len()],
    }
}
