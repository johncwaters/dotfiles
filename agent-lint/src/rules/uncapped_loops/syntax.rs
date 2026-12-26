use crate::pattern::Pattern;
use crate::source::syntax::Place;

const MAX_PATH_BYTES: usize = 200;
static PLAIN_PATH: Pattern = Pattern::new(r"^[\w$]+(?:\.#?[\w$]+)+$");

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    Closures,
    SharedNames,
    Nothing,
}

pub struct ChangeShape {
    pub kind: &'static str,
    pub target: &'static str,
    pub value: &'static str,
}

pub struct LoopSyntax {
    pub condition_loops: &'static [&'static str],
    pub loops: &'static [&'static str],
    pub switches: &'static [&'static str],
    pub functions: &'static [&'static str],
    pub guards: &'static [&'static str],
    pub ways_out: &'static [&'static str],
    pub break_kind: &'static str,
    pub raise_kind: &'static str,
    pub exit_calls: &'static [&'static str],
    pub assertions: &'static [&'static str],
    pub catches: &'static [&'static str],
    pub steps: &'static [&'static str],
    pub changes: &'static [ChangeShape],
    pub calls: &'static str,
    pub awaits: &'static str,
    pub names: &'static [&'static str],
    pub members: &'static [&'static str],
    pub not_operators: &'static [&'static str],
    pub comparisons: &'static [&'static str],
    pub declarations: &'static [&'static str],
    pub sharing: Sharing,
}

const fn change(kind: &'static str, target: &'static str, value: &'static str) -> ChangeShape {
    ChangeShape { kind, target, value }
}

pub static SCRIPT: LoopSyntax = LoopSyntax {
    condition_loops: &["while_statement", "do_statement"],
    loops: &["while_statement", "do_statement", "for_statement", "for_in_statement"],
    switches: &["switch_statement"],
    functions: &["function_declaration", "generator_function_declaration", "function_expression", "generator_function", "arrow_function", "method_definition"],
    guards: &["if_statement", "switch_statement"],
    ways_out: &["return_statement", "throw_statement", "break_statement"],
    break_kind: "break_statement",
    raise_kind: "throw_statement",
    exit_calls: &["process.exit"],
    assertions: &["assert", "assert.ok", "invariant"],
    catches: &["catch_clause"],
    steps: &["augmented_assignment_expression", "update_expression"],
    changes: &[
        change("assignment_expression", "left", "right"),
        change("augmented_assignment_expression", "left", "right"),
        change("update_expression", "argument", ""),
        change("variable_declarator", "name", "value"),
        change("for_in_statement", "left", "right"),
    ],
    calls: "call_expression",
    awaits: "await_expression",
    names: &["identifier", "shorthand_property_identifier", "shorthand_property_identifier_pattern"],
    members: &["member_expression", "subscript_expression"],
    not_operators: &["unary_expression"],
    comparisons: &["binary_expression"],
    declarations: &["variable_declarator"],
    sharing: Sharing::Closures,
};

pub static PYTHON: LoopSyntax = LoopSyntax {
    condition_loops: &["while_statement"],
    loops: &["while_statement", "for_statement"],
    switches: &[],
    functions: &["function_definition", "lambda", "class_definition"],
    guards: &["if_statement", "elif_clause"],
    ways_out: &["return_statement", "raise_statement", "break_statement"],
    break_kind: "break_statement",
    raise_kind: "raise_statement",
    exit_calls: &["sys.exit", "exit", "quit", "os._exit"],
    assertions: &["assert_statement"],
    catches: &["except_clause", "except_group_clause"],
    steps: &["augmented_assignment"],
    changes: &[
        change("assignment", "left", "right"),
        change("augmented_assignment", "left", "right"),
        change("named_expression", "name", "value"),
        change("for_statement", "left", "right"),
        change("for_in_clause", "left", "right"),
        change("as_pattern", "alias", ""),
    ],
    calls: "call",
    awaits: "await",
    names: &["identifier"],
    members: &["attribute", "subscript"],
    not_operators: &["not_operator"],
    comparisons: &["comparison_operator"],
    declarations: &[],
    sharing: Sharing::SharedNames,
};

pub static RUST: LoopSyntax = LoopSyntax {
    condition_loops: &["while_expression"],
    loops: &["while_expression", "for_expression", "loop_expression"],
    switches: &[],
    functions: &["function_item", "closure_expression", "async_block"],
    guards: &["if_expression", "match_expression"],
    ways_out: &["return_expression", "break_expression"],
    break_kind: "break_expression",
    raise_kind: "",
    exit_calls: &["process::exit", "std::process::exit", "bail", "anyhow::bail", "panic"],
    assertions: &["assert", "ensure", "anyhow::ensure"],
    catches: &[],
    steps: &["compound_assignment_expr"],
    changes: &[
        change("assignment_expression", "left", "right"),
        change("compound_assignment_expr", "left", "right"),
        change("let_declaration", "pattern", "value"),
        change("let_condition", "pattern", "value"),
        change("for_expression", "pattern", "value"),
    ],
    calls: "call_expression",
    awaits: "await_expression",
    names: &["identifier", "shorthand_field_identifier"],
    members: &["field_expression", "index_expression"],
    not_operators: &["unary_expression"],
    comparisons: &["binary_expression"],
    declarations: &["let_declaration"],
    sharing: Sharing::Nothing,
};

impl LoopSyntax {
    pub fn is_member(&self, place: Place) -> bool {
        self.members.contains(&place.kind())
    }

    pub fn is_path(&self, place: Place) -> bool {
        self.is_member(place) && place.range().len() <= MAX_PATH_BYTES && PLAIN_PATH.matches(place.text())
    }

    pub fn is_name_or_path_read(&self, place: Place) -> bool {
        self.is_name_read(place) || self.is_path(place)
    }

    pub fn is_name_read(&self, place: Place) -> bool {
        let names_a_part = || place.is_field("attribute") || place.is_field("name") && place.parent().is_some_and(|parent| parent.kind() == "keyword_argument");
        self.names.contains(&place.kind()) && !names_a_part()
    }

    pub fn is_await(&self, place: Place) -> bool {
        place.kind() == self.awaits && place.is_named()
    }

    pub fn is_call(&self, place: Place) -> bool {
        place.kind() == self.calls && place.is_named()
    }

    pub fn names_read_in<'source>(&self, place: Place<'source>) -> impl Iterator<Item = &'source str> {
        place.within().filter(|part| self.is_name_or_path_read(*part)).map(Place::text)
    }

    pub fn targets_of<'source>(&self, target: Place<'source>) -> Vec<&'source str> {
        let mut skipped_until = target.start();
        let mut names = Vec::new();
        for part in target.within().filter(|part| part.range().end > part.start()) {
            let is_default = part.is_field("right");
            if part.start() < skipped_until {
                continue;
            }
            if is_default || self.is_member(part) {
                skipped_until = part.range().end;
                names.extend((!is_default && self.is_path(part)).then_some(part.text()));
                continue;
            }
            names.extend(self.names.contains(&part.kind()).then_some(part.text()));
        }
        names
    }

    pub fn condition_of(guard: Place<'_>) -> Option<Place<'_>> {
        guard.field("condition").or_else(|| guard.field("value"))
    }
}
