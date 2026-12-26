use crate::source::syntax::Place;

const EXIT_KINDS: [&str; 3] = ["return_expression", "break_expression", "continue_expression"];
const EXIT_WORDS: [&str; 3] = ["return", "break", "continue"];
const BRANCH_WORDS: [&str; 2] = ["if", "else"];
const LOOP_KINDS: [&str; 2] = ["for_expression", "while_expression"];
const LOOP_WORDS: [&str; 2] = ["for", "while"];

#[derive(PartialEq, Eq)]
enum Ending {
    Value,
    Exit,
    Statement,
}

fn is_named_code(place: &Place) -> bool {
    place.is_named() && !place.kind().ends_with("comment")
}

fn last_code_child(block: Place) -> Option<Place> {
    block.children().filter(is_named_code).last()
}

fn is_branch_alone(expression: Place) -> bool {
    expression.kind() == "if_expression" && expression.field("alternative").is_none()
}

fn ending_of(block: Place) -> Ending {
    let Some(last) = last_code_child(block) else {
        return Ending::Statement;
    };
    let wrapped = if last.kind() == "expression_statement" { last.children().find(|child| child.is_named()) } else { None };
    let expression = wrapped.unwrap_or(last);
    if EXIT_KINDS.contains(&expression.kind()) {
        return Ending::Exit;
    }
    let is_loop_or_branch = expression.kind() == "if_expression" || LOOP_KINDS.contains(&expression.kind());
    let is_statement = last.kind().ends_with("_item") || is_loop_or_branch || last.text().ends_with(';');
    if is_statement { Ending::Statement } else { Ending::Value }
}

fn returns_nothing(block: Place) -> bool {
    block.parent().is_some_and(|owner| match owner.kind() {
        "function_item" => owner.field("return_type").is_none(),
        "for_expression" | "while_expression" | "loop_expression" => true,
        _ => is_branch_alone(owner),
    })
}

fn is_tail_value(statement: Place) -> bool {
    let Some(block) = statement.parent() else {
        return false;
    };
    let is_last = !statement.later_siblings().any(|sibling| is_named_code(&sibling));
    is_last && !returns_nothing(block) && !statement.text().ends_with(';')
}

fn is_plain_value(else_clause: Place) -> bool {
    let Some(owner) = else_clause.parent() else {
        return false;
    };
    let (Some(holder), Some(then_block), Some(else_block)) = (owner.parent(), owner.field("consequence"), last_code_child(else_clause)) else {
        return false;
    };
    if else_block.kind() != "block" || holder.kind() == "else_clause" {
        return false;
    }
    let endings = [ending_of(then_block), ending_of(else_block)];
    if holder.kind() == "expression_statement" {
        return is_tail_value(holder) && endings.iter().all(|ending| *ending == Ending::Value);
    }
    !endings.contains(&Ending::Statement) && endings.contains(&Ending::Value)
}

fn is_braced(word: &Place) -> bool {
    word.kind() == "token_tree" && word.text().starts_with('{')
}

fn ends_with_a_loop_or_branch(words: &[Place]) -> bool {
    let [earlier @ .., last] = words else {
        return false;
    };
    if !is_braced(last) {
        return false;
    }
    let is_boundary = |word: &Place| is_braced(word) || word.text() == ";";
    let header_start = earlier.iter().rposition(is_boundary).map_or(1, |boundary| boundary + 1);
    let header = earlier.get(header_start..).unwrap_or_default();
    let is_a_branch = header.first().is_some_and(|word| BRANCH_WORDS.contains(&word.text()));
    is_a_branch || header.iter().any(|word| LOOP_WORDS.contains(&word.text()))
}

fn macro_block_runs_statements(block: Place) -> bool {
    let words: Vec<Place> = block.children().filter(|child| !child.kind().ends_with("comment")).collect();
    let Some(last) = words.len().checked_sub(2).and_then(|index| words.get(index)).filter(|last| last.kind() != "{") else {
        return true;
    };
    if ends_with_a_loop_or_branch(&words[..words.len() - 1]) {
        return true;
    }
    let has_exit = words.iter().any(|word| EXIT_WORDS.contains(&word.text()));
    last.text() == ";" && !has_exit
}

fn macro_branch_runs_statements(branch: Place) -> bool {
    if branch.parent().is_none_or(|holder| holder.kind() != "token_tree") {
        return false;
    }
    let neighbours = [branch.previous_sibling(), branch.next_sibling()].map(|neighbour| neighbour.filter(|block| block.kind() == "token_tree"));
    let [Some(then_block), else_block] = neighbours else {
        return false;
    };
    else_block.is_none_or(|block| macro_block_runs_statements(then_block) || macro_block_runs_statements(block))
}

pub fn runs_statements(branch: Place) -> bool {
    if branch.kind() == "identifier" {
        return branch.text() == "else" && macro_branch_runs_statements(branch);
    }
    branch.parent().is_some_and(|clause| clause.kind() == "else_clause" && !is_plain_value(clause))
}
