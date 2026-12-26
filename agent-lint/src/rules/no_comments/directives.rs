use crate::language::Language;
use crate::pattern::Pattern;

struct Directive {
    languages: &'static [Language],
    pattern: Pattern,
    may_hold_prose: bool,
}

const EVERY_LANGUAGE: &[Language] = &[];
const RUBY: &[Language] = &[Language::Ruby, Language::HashText];
const BARE_CLOSINGS: [&str; 4] = ["-->", ">-->", "><!-->", "><!---->"];
const STATEMENT_WORDS: [&str; 24] = [
    "the",
    "this",
    "these",
    "that",
    "because",
    "when",
    "whenever",
    "we",
    "you",
    "must",
    "should",
    "so",
    "it",
    "its",
    "otherwise",
    "unless",
    "after",
    "before",
    "is",
    "are",
    "since",
    "our",
    "but",
    "why",
];

const fn directive(languages: &'static [Language], source: &'static str) -> Directive {
    Directive { languages, pattern: Pattern::new(source), may_hold_prose: false }
}

const fn command(languages: &'static [Language], source: &'static str) -> Directive {
    Directive { languages, pattern: Pattern::new(source), may_hold_prose: true }
}

static DIRECTIVES: [Directive; 42] = [
    directive(EVERY_LANGUAGE, r#"^///[ \t]*<(?:reference|amd-module)(?:[ \t]+(?:path|types|lib|name|resolution-mode|no-default-lib|preserve)="[^"\s]*")+[ \t]*/>$"#),
    directive(EVERY_LANGUAGE, r"^// ?@ts-check$"),
    directive(EVERY_LANGUAGE, r"^/\*[ \t]*(?:[@#]__(?:PURE|NO_SIDE_EFFECTS)__|@vite-ignore)[ \t]*\*/$"),
    directive(EVERY_LANGUAGE, r"^#[ \t]*-\*- coding: [\w-]+ -\*-$"),
    directive(EVERY_LANGUAGE, r"^#[ \t]*(?:shellcheck(?:[ \t]+(?:shell|source|source-path|external-sources|enable|extended-analysis)=\S+)+|yaml-language-server: \$schema=\S+)$"),
    directive(&[Language::Python], r"^#[ \t]*isort:[ \t]*(?:skip(?:_file)?|off|on|split|dont-add-imports?)$"),
    directive(EVERY_LANGUAGE, r"^#cloud-config$"),
    directive(EVERY_LANGUAGE, r#"^#[ \t]*(?:renovate:(?:[ \t]+\w+=(?:"[^"]*"|\S+))+|:schema \S+)$"#),
    directive(EVERY_LANGUAGE, r"^(?://|#|<!--)[ \t]*x-release-please-(?:(?:start-)?(?:version|major|minor|patch|date|version-date)|end)(?:[ \t]*-->)?$"),
    directive(EVERY_LANGUAGE, r"^(?://|#|<!--)[ \t]*(?:todo)?(?:ruleid: |ok: (?=\S*[._-]))[\w.-]+(?:[ \t]*-->)?$"),
    directive(&[Language::Go], r"^//go:build[ \t]+[!(]*[\w.]+\)*(?:[ \t]*(?:&&|\|\|)[ \t]*[!(]*[\w.]+\)*)*$"),
    directive(&[Language::Go], r"^//go:debug[ \t]+\w+=[\w.]+$"),
    directive(&[Language::Go], r"^//go:linkname[ \t]+[\w.]+(?:[ \t]+\S*[./]\S*)?$"),
    directive(&[Language::Go], r"^//go:wasm(?:export|import)(?:[ \t]+[\w./-]+){1,2}$"),
    directive(&[Language::Go], r"^//go:(?:fix inline|noescape|noinline|norace|nosplit|notinheap|uintptrescapes)$"),
    directive(&[Language::Go], r"^//export \w+$"),
    command(&[Language::Go], r"^//go:(?:embed|generate)[ \t]\S.*$"),
    command(&[Language::Go], r"^// ?\+(?:build|genclient|groupName|k8s|kubebuilder)(?:[ :=]\S*)*$"),
    directive(&[Language::Swift], r"^// ?swift-tools-version:[ \t]?[\d.]+$"),
    directive(RUBY, r"^#[ \t]*(?:frozen_string_literal: (?:true|false)|typed: \w+)$"),
    directive(&[Language::IgnoreFile], r"^#!include:\S+$"),
    directive(&[Language::Dockerfile], r"(?i)^#[ \t]*(?:syntax|escape|check)[ \t]*=[ \t]*\S+$"),
    directive(&[Language::Makefile], r"^##@[ \t]*\S.*$"),
    directive(&[Language::Sql], r"^--> statement-breakpoint$"),
    directive(&[Language::Sql], r"^--[ \t]*\+goose (?:Up|Down|StatementBegin|StatementEnd|NO TRANSACTION|ENVSUB (?:ON|OFF))$"),
    directive(&[Language::Sql], r"^--[ \t]*migrate:(?:up|down)(?: transaction:(?:true|false))?$"),
    directive(&[Language::Sql], r"^--[ \t]*name: \w+ :(?:one|many|exec|execrows|execresult|execlastid|copyfrom|batchexec|batchone|batchmany)$"),
    command(&[Language::Starlark], r"^# (?:gazelle:\w+(?:[ \t]+\S+)*|keep)$"),
    directive(&[Language::Starlark], r"^# ?buildifier: (?:leave-alone|keep sorted|do not sort|disable=[\w-]+(?:, ?[\w-]+)*)$"),
    directive(&[Language::PowerShell], POWERSHELL_REQUIREMENT),
    directive(&[Language::PowerShell], r"(?i)^#(?:region(?:[ \t]+[\w-]+)?|endregion)$"),
    directive(&[Language::SlashText], r"^/// ?@\w+(?:\.\w+)*(?:\(.*\))?$"),
    directive(&[Language::TypeScript, Language::Tsx], WEBPACK_COMMENT),
    directive(&[Language::Markdown, Language::Mdx], MARKDOWN_MARKER),
    directive(&[Language::Markdown, Language::Mdx], CONTENTS_MARKER),
    directive(&[Language::Markdown, Language::Mdx], READER_COMMAND),
    command(&[Language::Markdown, Language::Mdx], r"^<!--[ \t]*cspell:[ \t]?\w+(?:[ \t]+[\w'-]+)*[ \t]*-->$"),
    directive(&[Language::Mdx], r"^/\*[ \t]*[\w:./@-]+[ \t]*\*/$"),
    directive(&[Language::GraphQl], r#"^#[ \t]*import (?:[\w*., ]+ from )?["'][^"'\s]+["']$"#),
    command(&[Language::Notebook], r"^#\|[ \t]*(?:[\w.-]+:.*|- .*)$"),
    directive(&[Language::Notebook], r"^#\|[ \t]*(?:default_exp|exporti?|exports|exec_doc|filter_stream|hide(?:_\w+)?)(?:[ \t]+[\w.-]+){0,2}$"),
    directive(&[Language::Notebook], r"^#[ \t]?@(?:param(?:[ \t]*(?:\[.*\]|\{.*\}))*|(?:title|markdown)\b.*)$"),
];

const CONTENTS_MARKER: &str = concat!(
    r"^<!--[ \t]*(?:(?:START|END) doctoc(?: generated TOC)?(?: please keep comment here to allow auto update)?",
    r"|DON'T EDIT THIS SECTION, INSTEAD RE-RUN doctoc TO UPDATE",
    r"|ALL-CONTRIBUTORS-\w+:START - Do not remove or modify this section",
    r"|AUTO-GENERATED-CONTENT:START \([^()\s]*\)",
    r"|(?:BEGINNING|END) OF PRE-COMMIT-TERRAFORM DOCS HOOK",
    r"|mdformat-toc (?:start(?:[ \t]+--[\w=-]+)*|end)",
    r"|TOC(?:[ \t]+\w+:\S+)+)[ \t]*-->$",
);

const READER_COMMAND: &str =
    concat!(r"^<!--[ \t]*(?:#(?:region(?:[ \t]+[\w-]+)?|endregion)|embedme[ \t]+\S+|column_layout: \[[\d, ]+\]", r#"|\.(?:slide|element):(?:[ \t]+[\w-]+="[^"]*")+)[ \t]*-->$"#,);

const WEBPACK_COMMENT: &str = concat!(
    r"^/\*[ \t]*webpack(?:ChunkName|FetchPriority|Mode|Prefetch|Preload|Include|Exclude|Exports|Ignore):[ \t]*",
    r#"(?:"[^"*]*"|'[^'*]*'|true|false|-?\d+|/[^\s*]+/|\[[^\]*]*\])"#,
    r"(?:,[ \t]*webpack(?:ChunkName|FetchPriority|Mode|Prefetch|Preload|Include|Exclude|Exports|Ignore):[ \t]*",
    r#"(?:"[^"*]*"|'[^'*]*'|true|false|-?\d+|/[^\s*]+/|\[[^\]*]*\]))*[ \t]*\*/$"#,
);

const MARKDOWN_MARKER: &str = concat!(
    r"^<!--[ \t]*(?:",
    r"/?[\w:./@-]+",
    r"|(?:[\w:./@-]+[ \t]+){0,2}(?:START|END|BEGIN|STOP)(?:[ \t]+[\w:./@-]+){0,3}",
    r"|/?[\w./@-]*(?:[:_]|-(?:start|end|begin|stop)\b)[\w:./@-]*(?:[ \t]+[\w:./@=-]+){0,2}",
    r"|_?(?:header|footer):.*",
    r"|_?class:[ \t]*[\w-]+(?:[ \t]+[\w-]+){0,2}",
    r"|_?(?:paginate|theme|backgroundColor|backgroundImage|color|size|math|headingDivider):[ \t]*[\w#.:/'\x22-]+(?:\([^<>]*\))?",
    r"|omit (?:in|from) toc",
    r")?[ \t]*-->$",
);

const POWERSHELL_REQUIREMENT: &str = concat!(
    r"(?i)^#requires(?:[ \t]+-(?:Version[ \t]+[\d.]+|PSEdition[ \t]+\w+|RunAsAdministrator|ShellId[ \t]+[\w.]+",
    r"|(?:Modules?|PSSnapin|Assembly)[ \t]+(?:@\{[^{}]*\}|[\w.'\x22-]+)(?:[ \t]*,[ \t]*(?:@\{[^{}]*\}|[\w.'\x22-]+))*))+$",
);

static MARKUP_MARKER: Pattern = Pattern::new(concat!(
    r"^(?:<!--(?:-?>|\s*-->|\s*(?:<!)?\[endif\]\s*-->|(?!(?:[A-Za-z0-9]+[-_:]+){4})[\w:-]+-->",
    r#"|\s*#(?:include|echo|set|if|elif|else|endif|config|exec|fsize|flastmod|printenv)(?:\s+\w+=(?:"[^"]*"|'[^']*'|[^\s"']+))*\s*-->)"#,
    r"|\{\{--\s*(?:(?:blade-formatter|prettier|format)-[a-z-]+)?\s*--\}\})$",
));
static CONDITION: Pattern = Pattern::new(concat!(
    r"^<!--\[if[ \t]+[!(]*(?:[lg]te?[ \t]+)?(?:IE|mso|vml|true|false|support\w+|WindowsEdition)(?:[ \t]+\d[\d.]*)?\)*",
    r"(?:[ \t]*[&|][ \t]*[!(]*(?:[lg]te?[ \t]+)?(?:IE|mso|vml|true|false|support\w+|WindowsEdition)(?:[ \t]+\d[\d.]*)?\)*)*\][ \t]*(?:>|-->)",
));

fn ends_at_its_condition(line: &str) -> bool {
    let after_condition: String = line.rsplit(']').next().unwrap_or_default().split_whitespace().collect();
    !line.contains("<![endif]") && BARE_CLOSINGS.contains(&after_condition.as_str())
}

pub fn conditional_markup(lines: &[&str]) -> Vec<bool> {
    let mut is_conditional = vec![false; lines.len()];
    let mut index = 0;
    while index < lines.len() {
        let last = (index..lines.len()).find(|number| lines[*number].ends_with("-->")).unwrap_or(lines.len() - 1);
        let is_alone = last == index && ends_at_its_condition(lines[index]);
        if CONDITION.matches(lines[index]) && (is_alone || lines[last].contains("<![endif]")) {
            is_conditional[index..=last].fill(true);
        }
        index = last + 1;
    }
    is_conditional
}

fn says_a_sentence_in_lower_case(text: &str) -> bool {
    let unquoted = text.split(['"', '\'', '`']).step_by(2);
    unquoted.flat_map(str::split_whitespace).any(|word| STATEMENT_WORDS.contains(&word.trim_end_matches([',', '.', ';', ':'])))
}

pub fn says_a_sentence(text: &str) -> bool {
    says_a_sentence_in_lower_case(&text.to_ascii_lowercase())
}

pub fn is_directive(line: &str, language: Language) -> bool {
    let is_marker = matches!(language, Language::Markup | Language::Astro) && MARKUP_MARKER.matches(line);
    is_marker
        || DIRECTIVES
            .iter()
            .filter(|known| known.languages.is_empty() || known.languages.contains(&language))
            .any(|known| known.pattern.matches(line) && !(known.may_hold_prose && says_a_sentence_in_lower_case(line)))
}
