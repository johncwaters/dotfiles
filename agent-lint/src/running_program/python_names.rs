use crate::pattern::Pattern;
use std::collections::HashMap;

static PLAIN_IMPORT: Pattern = Pattern::new(r"(?m)^[ \t]*import[ \t]+([^\n;(]+)");
static FROM_IMPORT: Pattern = Pattern::new(r"(?m)^[ \t]*from[ \t]+(\.*)([\w.]*)[ \t]+import[ \t]*(\([^)]*\)|(?:[^\n;\\]|\\\r?\n)+)");
static CALLED_NAME: Pattern = Pattern::new(r"(?<![\w.])([A-Za-z_]\w*)((?:\.\w+)*)\s*\(");

pub struct Bound<'code> {
    pub name: &'code str,
    pub local_name: &'code str,
}

pub struct PythonImport<'code> {
    pub dot_count: usize,
    pub module: &'code str,
    pub names: Vec<Bound<'code>>,
}

fn bound_in(listed: &str) -> impl Iterator<Item = Bound<'_>> {
    listed.split(',').filter_map(|entry| {
        let mut words = entry.split(|letter: char| letter.is_whitespace() || "()\\".contains(letter)).filter(|word| !word.is_empty());
        let name = words.next()?;
        Some(Bound { name, local_name: words.next_back().unwrap_or(name) })
    })
}

pub fn python_imports(code: &str) -> Vec<PythonImport<'_>> {
    let plain = PLAIN_IMPORT.captures_in(code).into_iter().flat_map(|found| bound_in(found.group(1)));
    let modules = plain.map(|bound| PythonImport { dot_count: 0, module: bound.name, names: Vec::new() });
    let from = FROM_IMPORT.captures_in(code).into_iter();
    modules.chain(from.map(|found| PythonImport { dot_count: found.group(1).len(), module: found.group(2), names: bound_in(found.group(3)).collect() })).collect()
}

pub struct FullNames<'code> {
    by_local_name: HashMap<&'code str, String>,
}

impl<'code> FullNames<'code> {
    pub fn read(code: &'code str) -> Self {
        let renamed = PLAIN_IMPORT.captures_in(code).into_iter().flat_map(|found| bound_in(found.group(1)).collect::<Vec<_>>());
        let mut by_local_name: HashMap<&str, String> = renamed.filter(|bound| bound.name != bound.local_name).map(|bound| (bound.local_name, bound.name.to_owned())).collect();
        for imported in python_imports(code).iter().filter(|imported| imported.dot_count == 0) {
            by_local_name.extend(imported.names.iter().map(|bound| (bound.local_name, format!("{}.{}", imported.module, bound.name))));
        }
        Self { by_local_name }
    }

    pub fn of_the_calls_in(&self, code: &str) -> String {
        let calls = CALLED_NAME.captures_in(code).into_iter();
        calls.filter_map(|call| self.by_local_name.get(call.group(1)).map(|full_name| format!("{full_name}{}(\n", call.group(2)))).collect()
    }
}
