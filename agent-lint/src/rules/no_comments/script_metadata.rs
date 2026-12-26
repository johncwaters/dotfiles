use crate::pattern::Pattern;
use crate::source::comments::RunLine;

static METADATA_LINE: Pattern = Pattern::new(r#"^#(?: *$| +(?:[\w."-]+ *=.*|\[[^#]*\],?|[\]"'}][^#]*)$)"#);

fn has_a_nested_comment(line: &str) -> bool {
    let unquoted = line.trim_start_matches('#').split('"').step_by(2);
    unquoted.flat_map(|part| part.split('\'').step_by(2)).any(|part| part.contains('#'))
}

pub fn metadata_lines(lines: &[RunLine]) -> Vec<bool> {
    let mut is_inside = false;
    let mut is_metadata = Vec::with_capacity(lines.len());
    for line in lines {
        let is_boundary = line.text == if is_inside { "# ///" } else { "# /// script" };
        is_metadata.push(is_boundary || (is_inside && METADATA_LINE.matches(line.text) && !has_a_nested_comment(line.text)));
        is_inside = is_inside != is_boundary;
    }
    is_metadata
}
