use crate::text::is_word_byte;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    TypeScript,
    Tsx,
    Python,
    Rust,
    Go,
    Java,
    C,
    CSharp,
    Swift,
    Kotlin,
    Scala,
    Dart,
    Php,
    Groovy,
    GdScript,
    Shell,
    Ruby,
    Perl,
    Lua,
    SlashText,
    HashText,
    Starlark,
    Zig,
    Css,
    NestedCss,
    Sql,
    Haskell,
    Terraform,
    GraphQl,
    Clojure,
    Erlang,
    OCaml,
    PowerShell,
    Batch,
    Vim,
    Justfile,
    Makefile,
    Dockerfile,
    IgnoreFile,
    Yaml,
    WorkflowStep,
    Toml,
    Jsonc,
    Conf,
    Ini,
    Markup,
    Astro,
    Markdown,
    Mdx,
    Notebook,
    QuotedMarkup,
    OtherScript,
}

const TEST_FOLDERS: [&str; 5] = ["test", "tests", "__tests__", "spec", "e2e"];

struct Known {
    language: Language,
    name: &'static str,
    extensions: &'static [&'static str],
}

const fn known(language: Language, name: &'static str, extensions: &'static [&'static str]) -> Known {
    Known { language, name, extensions }
}

const KNOWN_LANGUAGES: &[Known] = &[
    known(Language::TypeScript, "typescript", &["ts", "mts", "cts"]),
    known(Language::Tsx, "tsx", &["tsx", "js", "mjs", "cjs", "jsx"]),
    known(Language::Python, "python", &["py", "pyi"]),
    known(Language::Rust, "rust", &["rs"]),
    known(Language::Go, "go", &["go"]),
    known(Language::Java, "java", &["java"]),
    known(Language::C, "c", &["c", "h", "cc", "cpp", "hpp"]),
    known(Language::CSharp, "csharp", &["cs"]),
    known(Language::Swift, "swift", &["swift"]),
    known(Language::Kotlin, "kotlin", &["kt", "kts"]),
    known(Language::Scala, "scala", &["scala"]),
    known(Language::Dart, "dart", &["dart"]),
    known(Language::Php, "php", &["php"]),
    known(Language::Groovy, "groovy", &["groovy"]),
    known(Language::GdScript, "gdscript", &["gd"]),
    known(Language::Shell, "shell", &["sh", "bash", "zsh"]),
    known(Language::Ruby, "ruby", &["rb"]),
    known(Language::Perl, "perl", &["pl", "pm"]),
    known(Language::Lua, "lua", &["lua"]),
    known(Language::SlashText, "slash-commented text", &["proto", "sol", "cxx", "hh", "gradle", "glsl", "gdshader", "wgsl", "m", "prisma"]),
    known(Language::HashText, "hash-commented text", &["fish", "r", "jl", "tcl", "nix", "cmake", "ex", "exs"]),
    known(Language::Starlark, "starlark", &["bzl"]),
    known(Language::Zig, "zig", &["zig"]),
    known(Language::Css, "css", &["css"]),
    known(Language::NestedCss, "scss", &["scss", "sass", "less"]),
    known(Language::Sql, "sql", &["sql"]),
    known(Language::Haskell, "haskell", &["hs", "elm"]),
    known(Language::Terraform, "terraform", &["tf", "tfvars", "hcl"]),
    known(Language::GraphQl, "graphql", &["graphql", "gql"]),
    known(Language::Clojure, "clojure", &["clj", "cljs", "cljc", "edn"]),
    known(Language::Erlang, "erlang", &["erl", "hrl"]),
    known(Language::OCaml, "ocaml", &["ml", "mli"]),
    known(Language::PowerShell, "powershell", &["ps1", "psm1"]),
    known(Language::Batch, "batch", &["bat", "cmd"]),
    known(Language::Vim, "vim", &["vim"]),
    known(Language::Justfile, "justfile", &["just"]),
    known(Language::Makefile, "makefile", &["mk"]),
    known(Language::Dockerfile, "dockerfile", &["dockerfile"]),
    known(Language::IgnoreFile, "ignore file", &[]),
    known(Language::Yaml, "yaml", &["yml", "yaml"]),
    known(Language::WorkflowStep, "workflow step", &[]),
    known(Language::Toml, "toml", &["toml"]),
    known(Language::Jsonc, "jsonc", &["jsonc", "json5"]),
    known(Language::Conf, "conf", &["conf"]),
    known(Language::Ini, "ini", &["ini"]),
    known(Language::Markup, "markup", &["html", "htm", "vue", "svelte"]),
    known(Language::Astro, "astro", &["astro"]),
    known(Language::Markdown, "markdown", &["md", "markdown"]),
    known(Language::Mdx, "mdx", &["mdx"]),
    known(Language::Notebook, "notebook", &["ipynb"]),
    known(Language::QuotedMarkup, "markup in a page's script", &[]),
    known(Language::OtherScript, "script", &[]),
];

const LANGUAGES_BY_FILE_NAME: &[(Language, &[&str])] = &[
    (Language::HashText, &["gemfile", "rakefile"]),
    (Language::Starlark, &["build.bazel", "workspace.bazel", "module.bazel"]),
    (Language::Justfile, &["justfile", ".justfile"]),
    (Language::Makefile, &["makefile", "gnumakefile"]),
    (Language::Dockerfile, &["dockerfile", "containerfile"]),
    (Language::Ini, &[".editorconfig"]),
    (Language::Shell, &[".profile"]),
];

const SHELL_STARTUP_NAMES: &[&str] =
    &["bashrc", "bashenv", "bash_profile", "bash_login", "bash_logout", "bash_aliases", "zshrc", "zshenv", "zsh_profile", "zsh_login", "zsh_logout", "zsh_aliases", "zprofile", "zlogin", "zlogout"];

fn is_ignore_file(lowered_name: &str) -> bool {
    lowered_name.ends_with(".dockerignore") || lowered_name.strip_prefix('.').is_some_and(|name| name.ends_with("ignore") && name.bytes().all(is_word_byte))
}

fn is_compiler_config(lowered_name: &str) -> bool {
    lowered_name.ends_with(".json") && ["tsconfig.", "jsconfig."].iter().any(|opening| lowered_name.starts_with(opening))
}

fn is_named_dockerfile(lowered_name: &str) -> bool {
    ["dockerfile.", "containerfile."].iter().filter_map(|opening| lowered_name.strip_prefix(opening)).any(|stage| stage.bytes().all(|byte| is_word_byte(byte) || byte == b'-'))
}

impl Language {
    pub fn name(self) -> &'static str {
        KNOWN_LANGUAGES.iter().find(|entry| entry.language == self).map_or("unnamed", |entry| entry.name)
    }

    pub fn grammar(self) -> Option<tree_sitter::Language> {
        match self {
            Self::TypeScript => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
            Self::Tsx => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
            Self::Python | Self::Notebook => Some(tree_sitter_python::LANGUAGE.into()),
            Self::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
            Self::Go => Some(tree_sitter_go::LANGUAGE.into()),
            _ => None,
        }
    }

    pub fn is_shell(self) -> bool {
        matches!(self, Self::Shell | Self::WorkflowStep)
    }

    fn of_extension(extension: &str) -> Option<Self> {
        KNOWN_LANGUAGES.iter().find(|entry| entry.extensions.contains(&extension)).map(|entry| entry.language)
    }

    fn of_name(file_name: &str) -> Option<Self> {
        let lowered = file_name.to_ascii_lowercase();
        let named = LANGUAGES_BY_FILE_NAME.iter().find(|(_, names)| names.contains(&lowered.as_str())).map(|(language, _)| *language);
        let by_shape = [
            (lowered.ends_with(".blade.php"), Self::Markup),
            (is_ignore_file(&lowered), Self::IgnoreFile),
            (is_compiler_config(&lowered), Self::Jsonc),
            (is_named_dockerfile(&lowered), Self::Dockerfile),
        ];
        named.or_else(|| by_shape.into_iter().find(|(is_shaped_so, _)| *is_shaped_so).map(|(_, language)| language))
    }

    fn of_interpreter(word: &str) -> Option<Self> {
        let program = word.rsplit('/').next().unwrap_or(word);
        let versionless = program.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
        match program {
            "sh" | "bash" | "zsh" | "ksh" | "dash" => Some(Self::Shell),
            "uv" => Some(Self::Python),
            "node" | "nodejs" | "bun" => Some(Self::Tsx),
            "deno" | "tsx" | "ts-node" => Some(Self::TypeScript),
            "ruby" => Some(Self::Ruby),
            "perl" => Some(Self::Perl),
            _ => match versionless {
                "python" | "pypy" => Some(Self::Python),
                "php" => Some(Self::Php),
                "lua" | "luajit" => Some(Self::Lua),
                _ => None,
            },
        }
    }

    fn of_shebang(content: &str) -> Option<Self> {
        let interpreter_line = content.strip_prefix("#!")?.lines().next()?;
        interpreter_line.split_whitespace().find_map(Self::of_interpreter).or(Some(Self::OtherScript))
    }

    pub fn of_file(file_path: &str, content: &str) -> Option<Self> {
        let file_name = file_name_of(file_path);
        let by_extension = || extension_of(file_path).and_then(|extension| Self::of_extension(&extension));
        if let Some(language) = Self::of_name(file_name).or_else(by_extension) {
            return Some(language);
        }
        if SHELL_STARTUP_NAMES.contains(&file_name.trim_start_matches('.')) {
            return Some(Self::Shell);
        }
        Self::of_shebang(content).filter(|language| *language != Self::OtherScript || extension_of(file_path).is_none())
    }
}

pub fn extension_of(file_path: &str) -> Option<String> {
    Path::new(file_path).extension().and_then(|extension| extension.to_str()).filter(|extension| !extension.is_empty()).map(str::to_ascii_lowercase)
}

pub fn is_test_file(file_path: &str) -> bool {
    let lowered = file_path.to_ascii_lowercase();
    let (folders, file_name) = lowered.rsplit_once('/').unwrap_or(("", &lowered));
    let is_named_for_tests = ["test.", "spec."].iter().any(|marker| file_name.match_indices(marker).any(|(start, _)| file_name[..start].ends_with(['.', '_', '-'])));
    let is_python_test = file_name.ends_with(".py") && (file_name.starts_with("test_") || file_name == "conftest.py");
    is_named_for_tests || is_python_test || folders.split('/').any(|folder| TEST_FOLDERS.contains(&folder))
}

pub fn file_name_of(file_path: &str) -> &str {
    Path::new(file_path).file_name().and_then(|name| name.to_str()).unwrap_or(file_path)
}

pub fn may_be_judged(file_path: &str) -> bool {
    let has_known_extension = extension_of(file_path).is_none_or(|extension| Language::of_extension(&extension).is_some());
    has_known_extension || Language::of_name(file_name_of(file_path)).is_some()
}
