use super::source::Source;
use crate::pattern::Pattern;
use crate::text::ceil_boundary;
use std::collections::HashSet;

const MAX_BYTES_IN_AN_IMPORT: usize = 4096;

static IMPORTED_MODULE: Pattern = Pattern::new(r#"\b(from|import|require\s*\(|import\s*\()\s*['"]([^'"\n]+)['"]"#);
static REPLACED_MODULE: Pattern = Pattern::new(r#"\.(?:mock|doMock|mockModule|unstable_mockModule|module)\(\s*(?:import\(\s*)?['"]([^'"\n]+)['"]"#);
static REPLACED_GLOBAL: Pattern = Pattern::new(r#"\bstubGlobal\(\s*['"](\w+)|\bspyOn\(\s*(?:globalThis|global|window)\s*,\s*['"](\w+)|\b(?:globalThis|global|window)\.(\w+)\s*=[^=]"#);
static PROCESS_MODULE: Pattern = Pattern::new(r"^(?:child_process|execa|zx|nano-spawn|tinyexec|cross-spawn)(?:/|$)");
static RUNNING_MODULE: Pattern = Pattern::new(concat!(
    r"^(?:child_process|cluster|https?|http2|net|tls|execa|zx|bun|nano-spawn|tinyexec|cross-spawn|undici|axios|node-fetch|got|ky|superagent|ws|supertest|light-my-request|eventsource",
    r"|socket\.io-client|cypress|detox|testcafe|taiko|webdriverio|selenium-webdriver|pg|postgres|mysql2|mssql|i?o?redis|mongodb|kafkajs|node-rdkafka|amqplib|testcontainers|vitest/browser)(?:/|$)",
    r"|playwright|puppeteer|(?:^|/|-)pty$|^@(?:wdio|testcontainers|vitest/browser|grpc/grpc-js)|^@modelcontextprotocol/sdk/client",
));

fn without_the_node_prefix(module: &str) -> &str {
    module.strip_prefix("node:").unwrap_or(module)
}

fn is_erased(text_before: &str) -> bool {
    let nearby = &text_before[ceil_boundary(text_before, text_before.len().saturating_sub(MAX_BYTES_IN_AN_IMPORT))..];
    let opening = nearby.rfind("import").max(nearby.rfind("export"));
    opening.is_some_and(|start| nearby[start + "import".len()..].trim_start().starts_with("type "))
}

pub fn modules_giving_names<'text>(source: &Source<'text>) -> Vec<&'text str> {
    let imported = IMPORTED_MODULE.captures_in(source.text).into_iter().filter(|found| source.is_code_at(found.range.start));
    let gives_names = imported.filter(|found| match found.group(1) {
        "from" => !is_erased(&source.text[..found.range.start]),
        opening => opening != "import",
    });
    gives_names.map(|found| found.group(2)).collect()
}

pub fn replaced_globals<'text>(source: &Source<'text>) -> Vec<&'text str> {
    let replaced = REPLACED_GLOBAL.captures_in(source.text).into_iter().filter(|found| source.is_code_at(found.range.start));
    replaced.flat_map(|found| [found.group(1), found.group(2), found.group(3)]).filter(|name| !name.is_empty()).collect()
}

pub struct RunningModules {
    pub are_real: bool,
    pub start_no_process: bool,
}

impl RunningModules {
    pub fn read(source: &Source) -> Self {
        let replaced: HashSet<&str> =
            REPLACED_MODULE.captures_in(source.text).iter().filter(|found| source.is_code_at(found.range.start)).map(|found| without_the_node_prefix(found.group(1))).collect();
        let mut imported = modules_giving_names(source).into_iter().map(without_the_node_prefix);
        Self { are_real: imported.any(|module| RUNNING_MODULE.matches(module) && !replaced.contains(module)), start_no_process: replaced.iter().any(|module| PROCESS_MODULE.matches(module)) }
    }
}
