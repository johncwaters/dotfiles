mod css;
mod markup;

use crate::file_kind::FileKind;
use crate::language::Language::{Astro, Css, Markup, Mdx, NestedCss, Php, QuotedMarkup, Tsx, TypeScript};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};

const STYLE_LANGUAGES: &[crate::language::Language] = &[Css, NestedCss, TypeScript, Tsx, Markup, Astro, Mdx, Php, QuotedMarkup];
const MARKUP_LANGUAGES: &[crate::language::Language] = &[Css, NestedCss, TypeScript, Tsx, Markup, Astro, Mdx, Php, QuotedMarkup];
const FONT_SIZE_LANGUAGES: &[crate::language::Language] = &[Css, NestedCss, Tsx, Markup, Astro, Mdx];

pub const UI_SLOP_STYLES: Rule = Rule {
    id: "ui-slop-styles",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test],
    counted: Counted { one: "UI template style tell", many: "UI template style tells" },
    why: "AI-template style tells (transition-all, hover scale, pulsing dots, gradient text, heavy weights, colored glows, off-grid pixel spacing, and pixel-nudged icons) make interfaces look generic and jittery",
    instead: "transition specific properties, drop hover scaling and colored glows, reserve pulse animations for skeleton loaders, use 4px grid spacing, and align icons with align-items: start and calc((1lh - size) / 2)",
    checks: &[Check::Text { languages: STYLE_LANGUAGES, offsets: css::style_slop_in }],
    rewrites: &[
        Rewrite {
            languages: &[Css, NestedCss],
            refused: ".card { transition: all 200ms ease; }",
            write: ".card { transition: border-color 200ms ease; }",
        },
        Rewrite {
            languages: &[TypeScript],
            refused: "export const cardClass = \"transition-all hover:scale-105 bg-clip-text font-extrabold shadow-purple-500 p-[13px] animate-pulse\";",
            write: "export const cardClass = \"font-semibold p-3\";",
        },
        Rewrite {
            languages: &[Tsx, Markup, Astro, Mdx, Php, QuotedMarkup],
            refused: "<div className=\"hover:scale-105 bg-clip-text font-extrabold shadow-purple-500 p-[13px] animate-pulse\">Card</div>",
            write: "<div className=\"font-semibold p-3\">Card</div>",
        },
        Rewrite {
            languages: &[Css],
            refused: ".row-icon { margin-top: 2px; }",
            write: ".row-icon { margin-block: calc((1lh - 16px) / 2); }",
        },
    ],
    passing: &[
        Passing { languages: &[Css], code: ".card { transition: opacity 150ms ease; box-shadow: 0 2px 8px rgba(0, 0, 0, 0.2); }" },
        Passing { languages: &[Css], code: ".btn:focus-visible { box-shadow: inset 0 0 0 2px #8b5cf6, 0 4px 12px rgba(0, 0, 0, 0.2); }" },
        Passing { languages: &[Css], code: ".radar-row[data-skeleton] > * { animation: radar-skeleton-pulse 1.2s ease-in-out infinite alternate; }" },
        Passing { languages: &[Tsx, Markup, Astro], code: "<div data-slot=\"skeleton\"\n  className=\"animate-pulse rounded-md\" />" },
        Passing { languages: &[Tsx, Markup, Astro], code: "<div className=\"p-[12px] p-[2px] font-semibold tracking-wider uppercase\">Label</div>" },
        Passing { languages: &[Css], code: ".badge-icon { position: absolute; top: 4px; }" },
    ],
};

pub const UI_SLOP_MARKUP: Rule = Rule {
    id: "ui-slop-markup",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test],
    counted: Counted { one: "UI markup slop tell", many: "UI markup slop tells" },
    why: "emoji icons, decorative pilcrow or section signs, and pixel-nudged icon elements degrade legibility and alignment",
    instead: "use monochrome vector icons aligned with line-height math and plain headings without decorative symbols",
    checks: &[Check::Text { languages: MARKUP_LANGUAGES, offsets: markup::markup_slop_in }],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript],
            refused: "export const heading = \"\u{00B6} Returns\";",
            write: "export const heading = \"Returns\";",
        },
        Rewrite {
            languages: &[Tsx, Markup, Astro, Mdx, Php, QuotedMarkup],
            refused: "<h2>\u{00B6} Returns</h2>",
            write: "<h2>Returns</h2>",
        },
        Rewrite {
            languages: &[Css, NestedCss],
            refused: ".badge::before { content: \"\u{1F680}\"; }",
            write: ".badge::before { content: \"\"; }",
        },
        Rewrite {
            languages: &[Tsx, Markup, Astro, Mdx],
            refused: "<span>\u{1F680} Launch</span>",
            write: "<span>Launch</span>",
        },
        Rewrite {
            languages: &[Tsx, Markup, Astro, Mdx],
            refused: "<CheckIcon className=\"mt-0.5\" />",
            write: "<CheckIcon />",
        },
    ],
    passing: &[
        Passing { languages: &[Tsx, Markup, Astro, Mdx], code: "<section><h2>Returns</h2><p>How to send it back</p></section>" },
        Passing { languages: &[Tsx, Markup, Astro, Mdx], code: "<CheckIcon className=\"absolute top-1\" />" },
    ],
};

pub const UI_FONT_SIZES: Rule = Rule {
    id: "ui-font-sizes",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[FileKind::Generated, FileKind::Test],
    counted: Counted { one: "font size past the 4-size limit", many: "font sizes past the 4-size limit" },
    why: "assigning a new font size to every line breaks visual hierarchy; weight and color should carry most distinctions",
    instead: "keep each UI component file to at most 4 distinct font sizes and use weight or color for secondary hierarchy",
    checks: &[Check::FileReports { languages: FONT_SIZE_LANGUAGES, reports: css::excess_font_sizes }],
    rewrites: &[
        Rewrite {
            languages: &[Tsx, Markup, Astro, Mdx],
            refused: "<div className=\"text-xs text-sm text-base text-lg text-xl\">Card</div>",
            write: "<div className=\"text-xs text-sm text-base text-lg\">Card</div>",
        },
        Rewrite {
            languages: &[Css, NestedCss],
            refused: ".a { font-size: 12px; }\n.b { font-size: 14px; }\n.c { font-size: 16px; }\n.d { font-size: 20px; }\n.e { font-size: 28px; }",
            write: ".a { font-size: 12px; }\n.b { font-size: 14px; }\n.c { font-size: 16px; }\n.d { font-size: 20px; }",
        },
    ],
    passing: &[
        Passing { languages: &[Tsx, Markup, Astro], code: "<div className=\"text-xs text-sm text-base text-lg\">Card</div>" },
        Passing { languages: &[Css], code: ":root { --type-xs: 11px; --type-sm: 13px; --type-md: 15px; --type-lg: 20px; --type-xl: 28px; }" },
    ],
};
