use crate::language::Language::{
    self, Astro, Batch, C, CSharp, Clojure, Conf, Css, Dart, Dockerfile, Erlang, GdScript, Go, GraphQl, Groovy, HashText, Haskell, IgnoreFile, Ini, Java, Jsonc, Justfile, Kotlin, Lua, Makefile,
    Markdown, Markup, Mdx, NestedCss, Notebook, OCaml, Perl, Php, PowerShell, Python, Ruby, Rust, Scala, Shell, SlashText, Sql, Starlark, Swift, Terraform, Toml, Tsx, TypeScript, Vim, Yaml, Zig,
};

pub const COMMENTED: &[Language] = &[
    TypeScript, Tsx, Python, Rust, Go, Java, C, CSharp, Swift, Kotlin, Scala, Dart, Php, Groovy, GdScript, Shell, Ruby, Perl, Lua, SlashText, HashText, Starlark, Zig, Css, NestedCss, Sql, Haskell,
    Terraform, GraphQl, Clojure, Erlang, OCaml, PowerShell, Batch, Vim, Justfile, Makefile, Dockerfile, IgnoreFile, Yaml, Toml, Jsonc, Conf, Ini, Markup, Astro, Markdown, Mdx, Notebook,
];
