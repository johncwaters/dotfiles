use crate::source::markup::is_markup;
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
}

const EXTENSIONS_BY_LANGUAGE: &[(Language, &[&str])] = &[
    (Language::TypeScript, &["ts", "mts", "cts"]),
    (Language::Tsx, &["tsx", "js", "mjs", "cjs", "jsx"]),
    (Language::Python, &["py", "pyi"]),
    (Language::Rust, &["rs"]),
    (Language::Go, &["go"]),
    (Language::Java, &["java"]),
    (Language::C, &["c", "h", "cc", "cpp", "hpp"]),
    (Language::CSharp, &["cs"]),
    (Language::Swift, &["swift"]),
    (Language::Kotlin, &["kt", "kts"]),
    (Language::Scala, &["scala"]),
    (Language::Dart, &["dart"]),
    (Language::Php, &["php"]),
    (Language::Groovy, &["groovy"]),
    (Language::GdScript, &["gd"]),
    (Language::Shell, &["sh", "bash", "zsh"]),
    (Language::Ruby, &["rb"]),
    (Language::Perl, &["pl", "pm"]),
    (Language::Lua, &["lua"]),
];

const SHELL_STARTUP_NAMES: &[&str] =
    &["bashrc", "bashenv", "bash_profile", "bash_login", "bash_logout", "bash_aliases", "zshrc", "zshenv", "zsh_profile", "zsh_login", "zsh_logout", "zsh_aliases", "zprofile", "zlogin", "zlogout"];

impl Language {
    pub fn name(self) -> &'static str {
        match self {
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::Python => "python",
            Self::Rust => "rust",
            Self::Go => "go",
            Self::Java => "java",
            Self::C => "c",
            Self::CSharp => "csharp",
            Self::Swift => "swift",
            Self::Kotlin => "kotlin",
            Self::Scala => "scala",
            Self::Dart => "dart",
            Self::Php => "php",
            Self::Groovy => "groovy",
            Self::GdScript => "gdscript",
            Self::Shell => "shell",
            Self::Ruby => "ruby",
            Self::Perl => "perl",
            Self::Lua => "lua",
        }
    }

    pub fn grammar(self) -> Option<tree_sitter::Language> {
        match self {
            Self::TypeScript => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
            Self::Tsx => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
            Self::Python => Some(tree_sitter_python::LANGUAGE.into()),
            Self::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
            Self::Go => Some(tree_sitter_go::LANGUAGE.into()),
            _ => None,
        }
    }

    fn of_extension(extension: &str) -> Option<Self> {
        EXTENSIONS_BY_LANGUAGE.iter().find(|(_, extensions)| extensions.contains(&extension)).map(|(language, _)| *language)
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
        interpreter_line.split_whitespace().find_map(Self::of_interpreter)
    }

    pub fn of_file(file_path: &str, content: &str) -> Option<Self> {
        if let Some(language) = extension_of(file_path).and_then(|extension| Self::of_extension(&extension)) {
            return Some(language);
        }
        let file_name = Path::new(file_path).file_name()?.to_str()?;
        if file_name == ".profile" || SHELL_STARTUP_NAMES.contains(&file_name.trim_start_matches('.')) {
            return Some(Self::Shell);
        }
        Self::of_shebang(content)
    }
}

pub fn extension_of(file_path: &str) -> Option<String> {
    Path::new(file_path).extension().and_then(|extension| extension.to_str()).filter(|extension| !extension.is_empty()).map(str::to_ascii_lowercase)
}

pub fn may_hold_code(file_path: &str) -> bool {
    extension_of(file_path).is_none_or(|extension| is_markup(&extension) || Language::of_extension(&extension).is_some())
}
