use super::Linter;
use super::reports::UNPARSED_CODE;
use serde_json::{Value, json};
use std::path::Path;

const OXLINT_CONFIG: &str = include_str!("../../tools/oxlint.json");
const RUFF_RULES: &str = include_str!("../../tools/ruff-rules.json");
const RUST_RULES: &str = include_str!("../../tools/rust-rules.json");
const CLIPPY_CONFIG: &str = include_str!("../../tools/clippy.toml");
pub const OXLINT_CONFIG_NAME: &str = "oxlint.json";
pub const OXLINT_DEFAULTS_CONFIG_NAME: &str = "oxlint-defaults.json";
const RUFF_RULES_NAME: &str = "ruff-rules.json";
const RUST_RULES_NAME: &str = "rust-rules.json";
const CLIPPY_CONFIG_NAME: &str = "clippy.toml";
const CODES_OF_THE_DEFAULT_CATEGORY_A_RULE_NAMES: [&str; 22] = [
    UNPARSED_CODE,
    "typescript(TS",
    "eslint(no-control-regex)",
    "eslint(no-self-assign)",
    "eslint(no-unassigned-vars)",
    "eslint(no-unused-expressions)",
    "eslint(no-unused-labels)",
    "eslint(no-unused-private-class-members)",
    "eslint(no-unused-vars)",
    "typescript(await-thenable)",
    "typescript(no-array-delete)",
    "typescript(no-duplicate-type-constituents)",
    "typescript(no-for-in-array)",
    "typescript(no-implied-eval)",
    "typescript(no-meaningless-void-operator)",
    "typescript(no-misused-spread)",
    "typescript(no-redundant-type-constituents)",
    "typescript(no-unsafe-unary-minus)",
    "typescript(no-useless-default-assignment)",
    "typescript(require-array-sort-compare)",
    "typescript(unbound-method)",
    "typescript(no-base-to-string)",
];

pub struct RuffRules {
    pub limit_codes: Vec<String>,
    pub general_codes: Vec<String>,
    pub ignored_codes: Vec<String>,
    pub settings: Vec<String>,
}

pub struct RuleData {
    oxlint_config: String,
    pub ruff: RuffRules,
    pub clippy_lints: Option<Vec<String>>,
    clippy_config: String,
}

fn names_in(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

impl RuffRules {
    fn of(rules: &Value) -> Self {
        let ignored_codes = names_in(&rules["settings"]["lint.ignore"]);
        let settings = ["limits", "settings"]
            .into_iter()
            .filter_map(|group| rules[group].as_object())
            .flatten()
            .filter(|(setting, _)| setting.as_str() != "lint.ignore")
            .map(|(setting, value)| format!("{setting}={value}"))
            .collect();
        Self { limit_codes: names_in(&rules["limitRules"]), general_codes: names_in(&rules["generalRules"]), ignored_codes, settings }
    }

    pub fn every_code(&self) -> Vec<String> {
        [self.limit_codes.as_slice(), &self.general_codes].concat()
    }
}

fn oxlint_defaults_config(base_config: &str) -> String {
    let mut parsed: Value = serde_json::from_str(base_config).unwrap_or_default();
    if let Some(root) = parsed.as_object_mut() {
        root.insert("categories".to_owned(), json!({ "correctness": "error" }));
        let rules = root.entry("rules").or_insert_with(|| json!({}));
        if let Some(map) = rules.as_object_mut() {
            map.insert("typescript/restrict-template-expressions".to_owned(), json!("off"));
            map.insert("typescript/unbound-method".to_owned(), json!(["error", { "ignoreStatic": true }]));
            map.insert(
                "no-unused-vars".to_owned(),
                json!(["error", {
                    "ignoreRestSiblings": true,
                    "varsIgnorePattern": "^_",
                    "argsIgnorePattern": "^_",
                    "caughtErrorsIgnorePattern": "^_",
                    "destructuredArrayIgnorePattern": "^_"
                }]),
            );
        }
    }
    parsed.to_string()
}

impl RuleData {
    pub fn built_in() -> Self {
        Self {
            oxlint_config: OXLINT_CONFIG.to_owned(),
            ruff: RuffRules::of(&serde_json::from_str(RUFF_RULES).unwrap_or_default()),
            clippy_lints: Some(names_in(&serde_json::from_str::<Value>(RUST_RULES).unwrap_or_default()["lints"])),
            clippy_config: CLIPPY_CONFIG.to_owned(),
        }
    }

    pub fn read_from(folder: &Path) -> Result<Self, String> {
        let text_of = |name: &str| std::fs::read_to_string(folder.join(name)).map_err(|failure| format!("{}: {failure}", folder.join(name).display()));
        let json_of = |name: &str| text_of(name).and_then(|text| serde_json::from_str::<Value>(&text).map_err(|failure| format!("{}: {failure}", folder.join(name).display())));
        let has_rust_rules = folder.join(RUST_RULES_NAME).exists();
        Ok(Self {
            oxlint_config: text_of(OXLINT_CONFIG_NAME)?,
            ruff: RuffRules::of(&json_of(RUFF_RULES_NAME)?),
            clippy_lints: if has_rust_rules { Some(names_in(&json_of(RUST_RULES_NAME)?["lints"])) } else { None },
            clippy_config: if has_rust_rules { text_of(CLIPPY_CONFIG_NAME)? } else { String::new() },
        })
    }

    pub fn write_configs_to(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::write(folder.join(OXLINT_CONFIG_NAME), &self.oxlint_config)?;
        std::fs::write(folder.join(OXLINT_DEFAULTS_CONFIG_NAME), oxlint_defaults_config(&self.oxlint_config))?;
        std::fs::write(folder.join(CLIPPY_CONFIG_NAME), &self.clippy_config)
    }

    fn oxlint_codes(&self) -> Vec<String> {
        let config: Value = serde_json::from_str(&self.oxlint_config).unwrap_or_default();
        let names = config["rules"].as_object().into_iter().flatten().map(|(name, _)| name.split_once('/').unwrap_or(("eslint", name)));
        names.map(|(plugin, rule_name)| format!("{plugin}({rule_name})")).collect()
    }

    pub fn limit_codes_of(&self, linter: Linter) -> Vec<String> {
        match linter {
            Linter::Oxlint => self.oxlint_codes(),
            Linter::Ruff => self.ruff.limit_codes.clone(),
            Linter::Clippy => self.clippy_lints.clone().unwrap_or_default(),
            Linter::PythonScopes | Linter::ImportCircles => vec!["house(".to_owned()],
            Linter::ShellCheck => vec!["SC".to_owned()],
            Linter::Ty => vec!["ty(".to_owned()],
            Linter::Biome | Linter::RepositoryRuff => Vec::new(),
        }
    }

    pub fn general_codes_of(&self, linter: Linter) -> Vec<String> {
        match linter {
            Linter::Ruff => [self.ruff.general_codes.as_slice(), &[UNPARSED_CODE.to_owned()]].concat(),
            Linter::Oxlint => CODES_OF_THE_DEFAULT_CATEGORY_A_RULE_NAMES.map(str::to_owned).to_vec(),
            Linter::ShellCheck => vec![UNPARSED_CODE.to_owned()],
            _ => Vec::new(),
        }
    }
}
