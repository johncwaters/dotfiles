use super::Finding;
use crate::language::extension_of;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

const LEAKED_ANY_CODES: [&str; 5] =
    ["typescript(no-unsafe-argument)", "typescript(no-unsafe-assignment)", "typescript(no-unsafe-call)", "typescript(no-unsafe-member-access)", "typescript(no-unsafe-return)"];
const TYPED_EXTENSIONS: [&str; 4] = ["ts", "tsx", "mts", "cts"];
const COMPILER_CODE_OPENING: &str = "typescript(TS";
const UNRESOLVED_TYPE_CODES: [&str; 15] = ["2304", "2305", "2307", "2318", "2503", "2580", "2583", "2584", "2591", "2592", "2593", "2688", "2732", "2792", "7016"];
const WORDS_FOR_AN_ERROR_TYPE: [&str; 4] = ["error typed", "`error` type", "of type error", "error array type"];

pub fn is_leaked_any(code: &str) -> bool {
    LEAKED_ANY_CODES.contains(&code)
}

fn without_listed_types(message: &str) -> String {
    match (message.find('['), message.rfind(']')) {
        (Some(start), Some(end)) if start < end => format!("{}{}", &message[..start], &message[end + 1..]),
        _ => message.to_owned(),
    }
}

pub fn is_error_typed(finding: &Finding) -> bool {
    let message = without_listed_types(&finding.message);
    is_leaked_any(&finding.code) && WORDS_FOR_AN_ERROR_TYPE.iter().any(|words| message.contains(words))
}

fn compiler_number(code: &str) -> Option<&str> {
    code.strip_prefix(COMPILER_CODE_OPENING)?.strip_suffix(')')
}

fn declared_packages(package_file: &Path) -> Vec<String> {
    let package: Value = std::fs::read_to_string(package_file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let declared = ["dependencies", "devDependencies"].into_iter().filter_map(|group| package[group].as_object());
    declared.flat_map(|group| group.keys().cloned()).collect()
}

fn has_a_missing_package(root: &Path, file_path: &str) -> bool {
    let folders: Vec<_> = Path::new(file_path).ancestors().skip(1).map(|folder| root.join(folder)).collect();
    let package_file = folders.iter().map(|folder| folder.join("package.json")).find(|candidate| candidate.exists());
    let is_installed = |package: &String| folders.iter().any(|folder| folder.join("node_modules").join(package).exists());
    package_file.is_some_and(|known| declared_packages(&known).iter().any(|package| !is_installed(package)))
}

pub fn paths_with_unresolved_types(root: &Path, findings: &[Finding]) -> HashSet<String> {
    let is_unresolved = |finding: &&Finding| compiler_number(&finding.code).is_some_and(|number| UNRESOLVED_TYPE_CODES.contains(&number)) || is_error_typed(finding);
    let mut unresolved: HashSet<String> = findings.iter().filter(is_unresolved).map(|finding| finding.path.clone()).collect();
    let leaking: HashSet<&String> = findings.iter().filter(|finding| is_leaked_any(&finding.code)).map(|finding| &finding.path).collect();
    unresolved.extend(leaking.into_iter().filter(|file_path| has_a_missing_package(root, file_path)).cloned());
    unresolved
}

pub fn is_typed_file(file_path: &str) -> bool {
    extension_of(file_path).is_some_and(|extension| TYPED_EXTENSIONS.contains(&extension.as_str()))
}

pub fn is_proven(finding: &Finding, unresolved_paths: &HashSet<String>) -> bool {
    let is_a_compiler_error = compiler_number(&finding.code).is_some();
    !is_a_compiler_error && (!is_leaked_any(&finding.code) || (is_typed_file(&finding.path) && !unresolved_paths.contains(&finding.path)))
}
