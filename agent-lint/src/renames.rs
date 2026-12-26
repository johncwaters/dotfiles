use crate::pattern::{Found, Pattern};
use std::collections::HashSet;

pub struct RenamedImport {
    pub statement: Pattern,
    pub renamed: Pattern,
}

pub struct RenamedPackage {
    pub import: Pattern,
    pub uses: Pattern,
}

impl RenamedImport {
    pub fn offsets_in(&self, code: &str) -> Vec<usize> {
        let statements = self.statement.ranges_in(code).into_iter();
        statements.flat_map(|statement| self.renamed.ranges_in(&code[statement.clone()]).into_iter().map(move |found| statement.start + found.end - 1)).collect()
    }
}

impl RenamedPackage {
    pub fn offsets_in(&self, text: &str, code: &str) -> Vec<usize> {
        let is_code = |start: usize| code[start..].trim_start().chars().next() == text[start..].trim_start().chars().next();
        let imports: Vec<Found> = self.import.captures_in(text).into_iter().filter(|import| is_code(import.range.start)).collect();
        if imports.is_empty() {
            return Vec::new();
        }
        let used_names: HashSet<&str> = self.uses.captures_in(code).iter().map(|found| found.group(1)).collect();
        imports.iter().filter(|import| used_names.contains(import.group(1))).map(|import| import.range.end - 1).collect()
    }
}
