const OPERATORS: [char; 4] = ['*', '+', '/', '-'];

fn after_digits(text: &str) -> Option<&str> {
    let rest = text.trim_start_matches(|letter: char| letter.is_ascii_digit() || letter == '_' || letter == '.');
    text.starts_with(|letter: char| letter.is_ascii_digit()).then_some(rest)
}

pub fn is_plain_number(text: &str) -> bool {
    let Some(mut rest) = after_digits(text.strip_prefix('-').unwrap_or(text)) else {
        return false;
    };
    while !rest.is_empty() {
        let Some(next) = rest.trim_start().strip_prefix(OPERATORS).and_then(|operand| after_digits(operand.trim_start())) else {
            return false;
        };
        rest = next;
    }
    true
}
