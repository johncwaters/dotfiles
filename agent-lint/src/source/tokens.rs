use super::section_ends::{blade_comment_end, data_section_end, php_heredoc_end, pod_comment_end, pod_end, recipe_shebang_end, ruby_block_end};
use super::token_ends::{
    attached_slash_end, backticked_end, block_end, character_end, conf_hash_end, double_quoted_end, erlang_character_end, escape_end, inline_code_end, isolated_hash_end, line_end_from,
    literal_quoted_end, long_bracket_end, long_comment_end, make_hash_end, multiline_quoted_end, nested_block_end, page_markup_end, php_hash_end, php_quoted_end, powershell_escape_end,
    powershell_quoted_end, quoted_end, slash_block_end, slash_comment_end, spaced_hash_end, sql_block_end, sql_quoted_end, style_url_end, template_comment_end, triple_quoted_end, yaml_quoted_end,
};
use crate::language::Language;

type EndOf = fn(&str, usize) -> Option<usize>;

pub enum Token {
    Comment(EndOf),
    Text(EndOf),
}

use Token::{Comment, Text};

const SLASH: &[Token] = &[Comment(slash_comment_end), Comment(slash_block_end), Text(triple_quoted_end), Text(quoted_end), Text(backticked_end), Text(escape_end)];
const PHP: &[Token] =
    &[Text(page_markup_end), Text(php_heredoc_end), Comment(slash_comment_end), Comment(slash_block_end), Comment(php_hash_end), Text(php_quoted_end), Text(backticked_end), Text(escape_end)];
const ZIG: &[Token] = &[Comment(slash_comment_end), Text(|text, start| line_end_from(text, start, "\\\\")), Text(quoted_end), Text(escape_end)];
const STYLE: &[Token] = &[Comment(slash_block_end), Text(quoted_end), Text(escape_end)];
const NESTED_STYLE: &[Token] = &[Text(style_url_end), Text(quoted_end), Comment(attached_slash_end), Comment(slash_block_end), Text(escape_end)];
const JSONC: &[Token] = &[Text(quoted_end), Comment(attached_slash_end), Comment(slash_block_end), Text(escape_end)];
const PYTHON: &[Token] = &[Comment(|text, start| line_end_from(text, start, "#")), Text(triple_quoted_end), Text(quoted_end), Text(escape_end)];
const HASH: &[Token] = &[Comment(ruby_block_end), Text(data_section_end), Comment(spaced_hash_end), Text(escape_end), Text(triple_quoted_end), Text(quoted_end)];
const PERL: &[Token] = &[Comment(pod_comment_end), Text(pod_end), Text(data_section_end), Comment(spaced_hash_end), Text(escape_end), Text(triple_quoted_end), Text(quoted_end)];
const JUST: &[Token] = &[Text(recipe_shebang_end), Comment(spaced_hash_end), Text(escape_end), Text(triple_quoted_end), Text(quoted_end), Text(backticked_end)];
const MAKE: &[Token] = &[Text(escape_end), Comment(make_hash_end), Text(double_quoted_end), Text(literal_quoted_end)];
const CONF: &[Token] = &[Comment(conf_hash_end), Text(double_quoted_end), Text(literal_quoted_end), Text(escape_end)];
const MARKUP: &[Token] = &[Comment(|text, start| block_end(text, start, "<!--", "-->")), Comment(blade_comment_end)];
const TEMPLATED_MARKUP: &[Token] = &[Comment(|text, start| block_end(text, start, "<!--", "-->")), Comment(template_comment_end)];
const MARKDOWN: &[Token] = &[Text(inline_code_end), Text(escape_end), Comment(|text, start| block_end(text, start, "<!--", "-->"))];
const MDX: &[Token] = &[Text(inline_code_end), Text(escape_end), Comment(|text, start| block_end(text, start, "<!--", "-->")), Comment(template_comment_end)];
const YAML: &[Token] = &[Comment(isolated_hash_end), Text(yaml_quoted_end), Text(escape_end)];
const TOML: &[Token] = &[
    Text(|text, start| block_end(text, start, "\"\"\"", "\"\"\"")),
    Text(|text, start| block_end(text, start, "'''", "'''")),
    Comment(|text, start| line_end_from(text, start, "#")),
    Text(double_quoted_end),
    Text(literal_quoted_end),
    Text(escape_end),
];
const TERRAFORM: &[Token] = &[Comment(spaced_hash_end), Comment(slash_comment_end), Comment(slash_block_end), Text(escape_end), Text(quoted_end)];
const SQL: &[Token] = &[Comment(|text, start| line_end_from(text, start, "--")), Comment(sql_block_end), Text(sql_quoted_end), Text(escape_end)];
const LUA: &[Token] = &[Comment(long_comment_end), Comment(|text, start| line_end_from(text, start, "--")), Text(long_bracket_end), Text(quoted_end), Text(escape_end)];
const HASKELL: &[Token] = &[
    Text(|text, start| block_end(text, start, "{-#", "#-}")),
    Comment(|text, start| nested_block_end(text, start, "{-", "-}")),
    Comment(|text, start| line_end_from(text, start, "--")),
    Text(double_quoted_end),
    Text(character_end),
    Text(escape_end),
];
const GRAPHQL: &[Token] = &[Comment(|text, start| line_end_from(text, start, "#")), Text(triple_quoted_end), Text(double_quoted_end), Text(escape_end)];
const CLOJURE: &[Token] = &[Comment(|text, start| line_end_from(text, start, ";")), Text(multiline_quoted_end), Text(escape_end)];
const ERLANG: &[Token] = &[Comment(|text, start| line_end_from(text, start, "%")), Text(erlang_character_end), Text(multiline_quoted_end), Text(quoted_end), Text(escape_end)];
const OCAML: &[Token] = &[
    Text(|text, start| text[start..].starts_with("(*)").then_some(start + 3)),
    Comment(|text, start| nested_block_end(text, start, "(*", "*)")),
    Text(multiline_quoted_end),
    Text(character_end),
    Text(escape_end),
];
const POWERSHELL: &[Token] = &[
    Comment(|text, start| block_end(text, start, "<#", "#>")),
    Comment(spaced_hash_end),
    Text(|text, start| block_end(text, start, "@\"\n", "\n\"@")),
    Text(|text, start| block_end(text, start, "@'\n", "\n'@")),
    Text(powershell_quoted_end),
    Text(powershell_escape_end),
];

pub fn tokens_of(language: Language) -> &'static [Token] {
    match language {
        Language::GdScript | Language::Python | Language::Starlark | Language::Notebook => PYTHON,
        Language::Ruby | Language::HashText => HASH,
        Language::Perl => PERL,
        Language::QuotedMarkup => &[],
        Language::Php => PHP,
        Language::Zig => ZIG,
        Language::Css => STYLE,
        Language::NestedCss => NESTED_STYLE,
        Language::Jsonc => JSONC,
        Language::Sql => SQL,
        Language::Lua => LUA,
        Language::Haskell => HASKELL,
        Language::Terraform => TERRAFORM,
        Language::GraphQl => GRAPHQL,
        Language::Clojure => CLOJURE,
        Language::Erlang => ERLANG,
        Language::OCaml => OCAML,
        Language::PowerShell => POWERSHELL,
        Language::Justfile => JUST,
        Language::Makefile => MAKE,
        Language::Yaml => YAML,
        Language::Toml => TOML,
        Language::Conf => CONF,
        Language::Markup => MARKUP,
        Language::Astro => TEMPLATED_MARKUP,
        Language::Markdown => MARKDOWN,
        Language::Mdx => MDX,
        _ => SLASH,
    }
}

pub fn has_heredocs(language: Language) -> bool {
    matches!(language, Language::Ruby | Language::Perl | Language::HashText | Language::Terraform)
}

pub fn line_openings(language: Language) -> &'static [&'static str] {
    match language {
        Language::Batch => &["::", "rem ", "@rem ", "@ rem "],
        Language::Vim => &["\""],
        Language::Dockerfile | Language::IgnoreFile => &["#"],
        Language::Ini => &["#", ";"],
        _ => &[],
    }
}
