mod attributes;
mod buttons;
mod dart;
mod markup_tags;
mod syntax_tags;

use crate::language::Language::{Astro, Dart, Markup, QuotedMarkup, Tsx};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use buttons::stateful_buttons;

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
        Check::Text { languages: &[Markup, Astro, QuotedMarkup], offsets: |masked| stateful_buttons(&masked.code, markup_tags::tags_in(&masked.code)) },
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
