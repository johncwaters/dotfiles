use crate::pattern::{Found, Pattern};
use crate::source::masked::MaskedText;
use crate::text::{ceil_boundary, floor_boundary};
use std::collections::HashSet;
use std::ops::Range;

const MAX_CLAUSE_BYTES: usize = 2000;
const MAX_MEMBER_BYTES: usize = 80;
const PACKAGE_NAMES: [&str; 2] = ["timers", "timersPromises"];
const CALLBACK_NAMES: [&str; 2] = ["setTimeout", "setInterval"];
const AWAITED_NAMES: [&str; 5] = ["setTimeout", "setInterval", "sleep", "delay", "waitForTimeout"];

static TIMER_MODULE: Pattern = Pattern::new(r#"\b(from|require|import)\s*\(?\s*['"`](?:node:)?timers(/promises)?['"`](?:\s*\)){0,2}"#);
static STATEMENT_OPENING: Pattern = Pattern::new(r"\b(?:import|export)\b");
static EXPORTED_AS: Pattern = Pattern::new(r"\b(setTimeout|setInterval|scheduler)\s+as\s+([\w$]+)");
static PACKAGE_AS: Pattern = Pattern::new(r"\*\s*as\s+([\w$]+)|^import\s+(?!type\b)([\w$]+)\s*(?:,|$)");
static ASSIGNMENT: Pattern = Pattern::new(r"(?:\b(?:const|let|var|import)\s+)?([\w$]+|\{[^{}]*\})\s*=\s*\(?\s*(?:await\s*)?$");
static UNPACKED_AS: Pattern = Pattern::new(r"\b(setTimeout|setInterval|scheduler)\s*:\s*([\w$]+)");
static MEMBER: Pattern = Pattern::new(r"^\s*\.\s*(setTimeout|setInterval|scheduler)\b(?!\s*[.(])");
static HELPER_IMPORT: Pattern = Pattern::new(r"\bimport\s+(?:[\w$]+\s*,\s*)?\{([^{}]*)\}|\{([^{}]*)\}\s*=\s*(?:\(?\s*await\s+import|require)\s*\(");
static HELPER_AS: Pattern = Pattern::new(r"\b(?:sleep|delay|waitForTimeout)\s*(?:\bas\b|:)\s*([\w$]+)");
static AWAITED_CALL: Pattern = Pattern::new(r"(?<=\bawait\s)[\w$]+\(()");
static PROMISIFIED: Pattern = Pattern::new(r"([\w$]+)\s*=\s*(?:\w+\.)?promisify\(\s*(?:\w+\.)?setTimeout\s*\)");
static DIRECT_TIMER_ALIAS: Pattern = Pattern::new(
    r"(?<![\w$])(?:(?:const|let|var)\s+)?(?>([\w$]+))(?:\s*:\s*(?:=>|[^=\n;]){1,120})?\s*=\s*(?:(?:window|globalThis|global|self|timers|timersPromises)\.)?(setTimeout|setInterval)\b(?!\s*[.(<])",
);
static DESTRUCTURED_GLOBAL_TIMER: Pattern = Pattern::new(r"\{([^{}]*)\}\s*=\s*(?:window|globalThis|global|self|timers|timersPromises)\b");
static BRACKET_TIMER: Pattern = Pattern::new(r#"\b(?:window|globalThis|global|self|timers|timersPromises)\s*(?:\?\.\s*)?\[\s*['"`]set(?:Timeout|Interval)['"`]\s*\]"#);
static BOUND_TIMER: Pattern = Pattern::new(r"(?<![\w$.])(?:(?:window|globalThis|global|self|timers|timersPromises)\.)?set(?:Timeout|Interval)\s*(?:\?\.|\.)\s*(?:call|apply|bind)\s*(?:\?\.\s*)?\(");

struct TimerImport<'code> {
    code: &'code str,
    module: Range<usize>,
    is_awaited: bool,
}

impl TimerImport<'_> {
    fn is_judged_by_its_calls(&self, timer_name: &str, new_name: &str) -> bool {
        match timer_name {
            "scheduler" => new_name == timer_name,
            _ if self.is_awaited => AWAITED_NAMES.contains(&new_name),
            _ => CALLBACK_NAMES.contains(&new_name),
        }
    }

    fn window(&self) -> Range<usize> {
        ceil_boundary(self.code, self.module.start.saturating_sub(MAX_CLAUSE_BYTES))..self.module.start
    }

    fn renamed_by(&self, renaming: &Pattern, clause: Range<usize>) -> Vec<usize> {
        let renamed = renaming.captures_in(&self.code[clause.clone()]).into_iter().filter(|found| !self.is_judged_by_its_calls(found.group(1), found.group(2)));
        renamed.map(|found| clause.start + found.range.end - 1).collect()
    }

    fn renamed_in_a_statement(&self) -> Vec<usize> {
        let window = self.window();
        let Some(opening) = STATEMENT_OPENING.ranges_in(&self.code[window.clone()]).pop() else {
            return Vec::new();
        };
        let clause = window.start + opening.start..window.end;
        let packages = PACKAGE_AS.captures_in(self.code[clause.clone()].trim_end());
        let renamed_packages = packages.iter().filter(|found| !PACKAGE_NAMES.contains(&found.group(1)) && !PACKAGE_NAMES.contains(&found.group(2)));
        renamed_packages.map(|_| self.module.start).chain(self.renamed_by(&EXPORTED_AS, clause)).collect()
    }

    fn renamed_in_an_assignment(&self) -> Vec<usize> {
        let window = self.window();
        let Some(assignment) = ASSIGNMENT.captures_in(&self.code[window.clone()]).pop() else {
            return Vec::new();
        };
        let target = assignment.group(1);
        if target.starts_with('{') {
            return self.renamed_by(&UNPACKED_AS, window.start + assignment.range.start..window.end);
        }
        let after = &self.code[self.module.end..floor_boundary(self.code, self.module.end + MAX_MEMBER_BYTES)];
        let member = MEMBER.captures_in(after).pop();
        let is_kept = match &member {
            Some(found) => self.is_judged_by_its_calls(found.group(1), target),
            None => after.trim_start().starts_with('.') || PACKAGE_NAMES.contains(&target),
        };
        if is_kept { Vec::new() } else { vec![self.module.start] }
    }
}

pub fn renamed_timers_in(masked: &MaskedText) -> Vec<usize> {
    let modules = TIMER_MODULE.captures_in(masked.text).into_iter().filter(|found| masked.code[found.range.start..].starts_with(found.group(1)));
    let renamed = modules.flat_map(|found| {
        let import = TimerImport { code: &masked.code, module: found.range.clone(), is_awaited: !found.group(2).is_empty() };
        if found.group(1) == "from" { import.renamed_in_a_statement() } else { import.renamed_in_an_assignment() }
    });
    let mut offsets: Vec<usize> = renamed.collect();
    if !masked.text.contains("setTimeout") && !masked.text.contains("setInterval") {
        return offsets;
    }
    offsets.extend(PROMISIFIED.captures_in(&masked.code).into_iter().filter(|found| !AWAITED_NAMES.contains(&found.group(1))).map(|found| found.range.start));
    offsets.extend(DIRECT_TIMER_ALIAS.captures_in(&masked.code).into_iter().filter(|found| !CALLBACK_NAMES.contains(&found.group(1))).map(|found| found.range.start));
    for destructured in DESTRUCTURED_GLOBAL_TIMER.captures_in(&masked.code) {
        if masked.code[..destructured.range.start].trim_end().ends_with(':') {
            continue;
        }
        for unpacked in UNPACKED_AS.captures_in(destructured.group(1)) {
            if !CALLBACK_NAMES.contains(&unpacked.group(2)) {
                offsets.push(destructured.range.start);
            }
        }
    }
    offsets.extend(BRACKET_TIMER.ranges_in(masked.text).into_iter().filter(|found| masked.code[found.start..].starts_with(&masked.text[found.start..found.start + 1])).map(|found| found.start));
    offsets.extend(BOUND_TIMER.ranges_in(&masked.code).into_iter().map(|found| found.start));
    offsets
}

pub fn renamed_sleeps_in(code: &str) -> Vec<Found<'_>> {
    let imports = HELPER_IMPORT.captures_in(code);
    let clauses = imports.iter().flat_map(|import| [import.group(1), import.group(2)]);
    let new_names: HashSet<&str> = clauses.flat_map(|clause| HELPER_AS.captures_in(clause)).map(|renamed| renamed.group(1)).collect();
    if new_names.is_empty() {
        return Vec::new();
    }
    let name_of = |call: &Found| code[call.range.clone()].trim_end_matches('(');
    AWAITED_CALL.captures_in(code).into_iter().filter(|call| new_names.contains(name_of(call)) && !AWAITED_NAMES.contains(&name_of(call))).collect()
}
