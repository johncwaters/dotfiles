pub(crate) mod attributes;
pub(crate) mod buttons;
mod dart;
pub(crate) mod markup_tags;
mod syntax_tags;
mod template_branches;
mod visible_text;

use crate::file_kind::FileKinds;
use crate::language::Language::{Astro, Dart, Markup, QuotedMarkup, Tsx, TypeScript};
use crate::pattern::Pattern;
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::markup;
use crate::source::masked::MaskedText;
use crate::source::syntax::SyntaxTree;
use attributes::attributes_in;
use buttons::{Tag, generic_buttons, stateful_buttons_with_vars};
use std::collections::HashSet;

static INLINE_ASSIGNMENT: Pattern = Pattern::new(r"\b([A-Za-z_$][\w$]*)\s*(?:\+|-)?=(?!=|>)");

fn record_handler_assignments(attributes: &str, declared: &HashSet<String>, stateful: &mut HashSet<String>) {
    for attribute in attributes_in(attributes) {
        let is_handler = attribute.name.starts_with("on:") || (attribute.name.starts_with("on") && attribute.name.len() > 2);
        if !is_handler || !attribute.value.starts_with('{') {
            continue;
        }
        let assigned = INLINE_ASSIGNMENT.captures_in(attribute.value).into_iter().map(|found| found.group(1)).filter(|target| declared.contains(*target));
        stateful.extend(assigned.map(str::to_owned));
    }
}

fn inline_reassigned_vars(tags: &[Tag<'_>], declared: &HashSet<String>, stateful: &mut HashSet<String>) {
    if declared.is_empty() {
        return;
    }
    for tag in tags {
        record_handler_assignments(tag.attributes, declared, stateful);
    }
}

fn markup_stateful_buttons(masked: &MaskedText) -> Vec<usize> {
    let tags = markup_tags::tags_in(&masked.code);
    let owned_scripts: Vec<String> = if masked.scripts.is_empty() && masked.text.contains("<script") { markup::scripts_in(masked.text, masked.language, false) } else { Vec::new() };
    let scripts = if masked.scripts.is_empty() { owned_scripts.as_slice() } else { masked.scripts };
    let mut declared = HashSet::new();
    let mut stateful = HashSet::new();
    if !scripts.is_empty()
        && masked.code.contains('{')
        && let Some(grammar) = TypeScript.grammar()
    {
        for script in scripts {
            SyntaxTree::read(script, &grammar, &FileKinds::unnamed(), |tree| {
                let bindings = syntax_tags::label_bindings_in(tree);
                declared.extend(bindings.declared.into_iter().map(str::to_owned));
                stateful.extend(bindings.stateful.into_iter().map(str::to_owned));
            });
        }
        inline_reassigned_vars(&tags, &declared, &mut stateful);
    }
    let stateful_refs: HashSet<&str> = stateful.iter().map(String::as_str).collect();
    stateful_buttons_with_vars(&masked.code, tags, &stateful_refs, &HashSet::new())
}

pub const BUTTON_LABELS: Rule = Rule {
    id: "constant-button-labels",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[],
    counted: Counted { one: "button whose label carries state", many: "buttons whose labels carry state" },
    why: "a label that turns into a progress word, a count, a spinner or another text hides what a press does and moves the button under the pointer",
    instead: "give the button one constant action label, disable it while it is busy, \
              and show the spinner, progress text, count or outcome as a sibling outside it",
    checks: &[
        Check::Tree { languages: &[Tsx], offsets: |tree| syntax_tags::stateful_buttons_in(tree) },
        Check::Text { languages: &[Markup, Astro, QuotedMarkup], offsets: markup_stateful_buttons },
        Check::Text { languages: &[Dart], offsets: dart::stateful_buttons_in },
    ],
    rewrites: &[
        Rewrite {
            languages: &[Tsx],
            refused: "const save = <button disabled={isSaving}>{isSaving ? \"Saving...\" : \"Save\"}</button>;",
            write: "const save = <><button disabled={isSaving}>Save</button>{isSaving && <Spinner />}</>;",
        },
        Rewrite { languages: &[Markup, Astro, QuotedMarkup], refused: "<button disabled>Saving...</button>", write: "<button disabled>Save</button>\n<p role=\"status\">Saving...</p>" },
        Rewrite {
            languages: &[Dart],
            refused: "final save = FilledButton(onPressed: isSaving ? null : save, child: Text(isSaving ? 'Saving...' : 'Save'));",
            write: "final save = Row(children: [FilledButton(onPressed: isSaving ? null : save, child: const Text('Save')), if (isSaving) const CircularProgressIndicator()]);",
        },
    ],
    passing: &[
        Passing { languages: &[Tsx, Astro], code: "<button aria-expanded={isOpen}><Icon className={isOpen ? 'rotate-90' : ''} />Details</button>" },
        Passing { languages: &[Tsx, Astro], code: "<Button onClick={commit}>Commit</Button>" },
        Passing { languages: &[Tsx, Markup, Astro, QuotedMarkup], code: "<button>Save as…</button>" },
        Passing { languages: &[Tsx], code: "const footer = <p>Terms & Conditions</p>;\nconst label = '<button>Saving...</button>';" },
        Passing { languages: &[Tsx], code: "const label = '<button>Saving...</button>';" },
        Passing { languages: &[Dart], code: "final menu = IconButton(icon: Icon(isOpen ? Icons.close : Icons.menu), onPressed: toggle);" },
        Passing { languages: &[Markup, Astro], code: "<span>Saving...</span>" },
    ],
};

pub const GENERIC_BUTTON_LABELS: Rule = Rule {
    id: "action-button-labels",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[],
    counted: Counted { one: "button with a generic label", many: "buttons with generic labels" },
    why: "a bare Submit, OK, or Confirm label forces the reader to re-read the surrounding form to know what clicking will do",
    instead: "name the specific action on the button, such as Send invite, Create term, or Archive class",
    checks: &[
        Check::Tree { languages: &[Tsx], offsets: |tree| syntax_tags::generic_buttons_in(tree) },
        Check::Text { languages: &[Markup, Astro, QuotedMarkup], offsets: |masked| generic_buttons(&masked.code, markup_tags::tags_in(&masked.code)) },
        Check::Text { languages: &[Dart], offsets: dart::generic_buttons_in },
    ],
    rewrites: &[
        Rewrite { languages: &[Tsx], refused: "const action = <button onClick={invite}>Submit</button>;", write: "const action = <button onClick={invite}>Send invite</button>;" },
        Rewrite { languages: &[Markup, Astro, QuotedMarkup], refused: "<button type=\"submit\">Confirm</button>", write: "<button type=\"submit\">Archive class</button>" },
        Rewrite {
            languages: &[Dart],
            refused: "final action = FilledButton(onPressed: invite, child: const Text('OK'));",
            write: "final action = FilledButton(onPressed: invite, child: const Text('Create term'));",
        },
    ],
    passing: &[
        Passing { languages: &[Tsx, Astro], code: "<button onClick={invite}>Send invite</button>" },
        Passing { languages: &[Tsx, Astro], code: "<button onClick={invite}>{confirm}</button>" },
        Passing { languages: &[Tsx, Astro], code: "<Button label={submit} />" },
        Passing { languages: &[Markup], code: "<Button :label=\"submit\" />" },
        Passing { languages: &[Tsx, Markup, Astro, QuotedMarkup], code: "<button>Confirm deletion</button>" },
        Passing { languages: &[Tsx, Astro], code: "<Button label=\"Create term\" />" },
        Passing { languages: &[Dart], code: "final action = FilledButton(onPressed: save, child: const Text('Send invite'));" },
        Passing { languages: &[Dart], code: "final action = FilledButton(onPressed: save, child: const Text(\"Click 'OK' to continue\"));" },
        Passing { languages: &[Dart], code: "final action = FilledButton(onPressed: save, child: const Text('Send invite', key: Key('submit')));" },
        Passing { languages: &[Markup, Astro], code: "<span>OK</span>" },
    ],
};
