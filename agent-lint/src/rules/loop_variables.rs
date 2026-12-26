use crate::language::Language::{Python, Tsx, TypeScript};
use crate::linters::{Linted, Linter};
use crate::rule::{Check, Counted, Counting, Passing, Rewrite, Rule, Stage};
use crate::source::syntax::{Place, SyntaxTree};
use std::collections::HashMap;

pub const LOOP_VARIABLES: Rule = Rule {
    id: "no-loop-variable-overwrite",
    stage: Stage::Write,
    counting: Counting::NetGrowth,
    skipped_files: &[],
    counted: Counted { one: "overwritten loop variable", many: "overwritten loop variables" },
    why: "the loop owns that name, so a body that changes it hides which item a line works on or how often the loop runs",
    instead: "give the new value its own name, or iterate the right items",
    checks: &[
        Check::Tree { languages: &[TypeScript, Tsx], offsets: overwrites_in },
        Check::Tree { languages: &[Python], offsets: python_overwrites_in },
        Check::Linter(Linted::by(Linter::Ruff, &["PLW2901"])),
    ],
    rewrites: &[
        Rewrite {
            languages: &[TypeScript, Tsx],
            refused: "for (let row of rows) {\n  row = row.trim();\n  send(row);\n}",
            write: "for (const row of rows) {\n  const trimmedRow = row.trim();\n  send(trimmedRow);\n}",
        },
        Rewrite { languages: &[Python], refused: "for row in rows:\n    row = row.strip()\n    send(row)", write: "for row in rows:\n    trimmed_row = row.strip()\n    send(trimmed_row)" },
    ],
    passing: &[
        Passing { languages: &[TypeScript, Tsx], code: "for (let i = 0; i < rows.length; i += 2) { total += rows[i]; }" },
        Passing { languages: &[TypeScript, Tsx], code: "for (let i = 0, best = 0; i < rows.length; i++) { best = Math.max(best, rows[i]); }" },
        Passing { languages: &[TypeScript, Tsx], code: "for (const row of rows) { row.count = 0; }" },
        Passing { languages: &[Python], code: "for row in rows:\n    row.count = 0" },
    ],
};

const LOOPS: [&str; 2] = ["for_statement", "for_in_statement"];
const CHANGES: [&str; 3] = ["assignment_expression", "augmented_assignment_expression", "update_expression"];
const MAX_HEADER_PLACES: usize = 1000;

struct OpenLoop<'source> {
    names: Vec<&'source str>,
    body_end: usize,
}

#[derive(Default)]
struct OpenLoops<'source> {
    loops: Vec<OpenLoop<'source>>,
    open_count_by_name: HashMap<&'source str, usize>,
}

impl<'source> OpenLoops<'source> {
    fn close_before(&mut self, offset: usize) {
        while let Some(ended) = self.loops.pop_if(|open_loop| open_loop.body_end <= offset) {
            for name in ended.names {
                self.open_count_by_name.entry(name).and_modify(|open_count| *open_count -= 1);
            }
        }
    }

    fn open(&mut self, names: Vec<&'source str>, body_end: usize) {
        for name in &names {
            *self.open_count_by_name.entry(name).or_default() += 1;
        }
        self.loops.push(OpenLoop { names, body_end });
    }

    fn owns(&self, name: &str) -> bool {
        self.open_count_by_name.get(name).is_some_and(|open_count| *open_count > 0)
    }
}

fn assigned_parts(target: Place<'_>) -> Vec<Place<'_>> {
    match target.kind() {
        "array_pattern" | "object_pattern" | "rest_pattern" | "parenthesized_expression" | "non_null_expression" => target.children().collect(),
        "assignment_pattern" | "object_assignment_pattern" => target.field("left").into_iter().collect(),
        "pair_pattern" => target.field("value").into_iter().collect(),
        _ => Vec::new(),
    }
}

fn names_in(target: Option<Place<'_>>) -> Vec<&str> {
    let mut names = Vec::new();
    let mut waiting: Vec<Place> = target.into_iter().collect();
    while let Some(part) = waiting.pop() {
        if matches!(part.kind(), "identifier" | "shorthand_property_identifier_pattern") {
            names.push(part.text());
        }
        waiting.extend(assigned_parts(part));
    }
    names
}

fn is_change(place: Place) -> bool {
    CHANGES.contains(&place.kind()) || (place.kind() == "for_in_statement" && place.field("kind").is_none())
}

fn changed_names(change: Place<'_>) -> Vec<&str> {
    names_in(change.field("left").or_else(|| change.field("argument")))
}

fn stepped_names(header: Place<'_>) -> Vec<&str> {
    header.within().take(MAX_HEADER_PLACES).filter(|place| is_change(*place)).flat_map(changed_names).collect()
}

fn names_owned_by(owner: Place<'_>) -> Vec<&str> {
    if owner.kind() == "for_in_statement" {
        let is_rebindable = owner.field("kind").is_some_and(|keyword| keyword.kind() == "let");
        return names_in(owner.field("left").filter(|_| is_rebindable));
    }
    let (Some(declaration), Some(increment)) = (owner.field("initializer"), owner.field("increment")) else {
        return Vec::new();
    };
    let stepped = stepped_names(increment);
    let declared = declaration.children().filter(|child| child.kind() == "variable_declarator").flat_map(|declarator| names_in(declarator.field("name")));
    declared.filter(|name| stepped.contains(name)).collect()
}

fn overwrites_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let mut open_loops = OpenLoops::default();
    let mut offsets = Vec::new();
    for place in tree.places() {
        open_loops.close_before(place.start());
        let owner = place.parent().filter(|parent| place.is_field("body") && LOOPS.contains(&parent.kind()));
        if let Some(names) = owner.map(names_owned_by).filter(|names| !names.is_empty()) {
            open_loops.open(names, place.range().end);
        }
        if is_change(place) {
            let overwritten = changed_names(place).into_iter().filter(|name| open_loops.owns(name));
            offsets.extend(overwritten.map(|_| place.start()));
        }
    }
    offsets
}

fn python_loop_targets(target: Option<Place<'_>>) -> Vec<&str> {
    let mut names = Vec::new();
    let mut pending: Vec<Place> = target.into_iter().collect();
    while let Some(part) = pending.pop() {
        match part.kind() {
            "identifier" if part.text() != "_" => names.push(part.text()),
            "pattern_list" | "tuple_pattern" | "list_pattern" | "list_splat_pattern" => pending.extend(part.children().filter(|child| child.is_named())),
            _ => {}
        }
    }
    names
}

fn python_case_captures(pattern: Place<'_>) -> Vec<&str> {
    let mut names = Vec::new();
    let mut pending = vec![pattern];
    while let Some(part) = pending.pop() {
        match part.kind() {
            "identifier" if part.text() != "_" => names.push(part.text()),
            "dotted_name" => {
                let parts: Vec<Place> = part.children().filter(|child| child.is_named()).collect();
                if parts.len() == 1 {
                    pending.push(parts[0]);
                }
            }
            "as_pattern" | "case_pattern" | "union_pattern" | "list_pattern" | "tuple_pattern" | "splat_pattern" => {
                pending.extend(part.children().filter(|child| child.is_named()));
            }
            "class_pattern" => pending.extend(part.children().filter(|child| child.is_named() && child.kind() != "dotted_name" && !child.is_field("name"))),
            "keyword_pattern" => pending.extend(part.children().filter(|child| child.is_named()).nth(1)),
            "dict_pattern" => {
                pending.extend(part.children().filter(|child| child.is_field("value") || child.kind() == "splat_pattern"));
            }
            _ => {}
        }
    }
    names
}

fn python_overwrites_in<'tree>(tree: &'tree SyntaxTree<'tree>) -> Vec<usize> {
    let mut open_loops = OpenLoops::default();
    let mut offsets = Vec::new();
    for place in tree.places() {
        open_loops.close_before(place.start());
        if let Some(owner) = place.parent().filter(|parent| place.kind() == "block" && parent.kind() == "for_statement" && place.is_field("body")) {
            let names = python_loop_targets(owner.field("left"));
            if !names.is_empty() {
                open_loops.open(names, place.range().end);
            }
        }
        if place.kind() == "named_expression"
            && let Some(name) = place.field("name").filter(|node| node.kind() == "identifier" && open_loops.owns(node.text()))
        {
            offsets.push(name.start());
        }
        if place.kind() == "case_pattern" && place.parent().is_some_and(|parent| parent.kind() == "case_clause") && python_case_captures(place).into_iter().any(|name| open_loops.owns(name)) {
            offsets.push(place.start());
        }
    }
    offsets
}
