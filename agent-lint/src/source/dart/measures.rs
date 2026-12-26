use super::DartCode;
use crate::pattern::Pattern;

static BRANCH: Pattern = Pattern::new(r"\b(?:if|for|while|case|catch)\b|&&|\|\||\?\?|\s\?\s");

#[derive(Clone, Copy, Default)]
pub struct Measures {
    pub line_count: usize,
    pub parameter_count: usize,
    pub complexity: usize,
    pub block_depth: usize,
}

fn line_openings(code: &str) -> Vec<usize> {
    let mut line_start = 0;
    let mut openings = Vec::new();
    for line in code.split('\n') {
        openings.extend(line.find(|letter: char| !letter.is_whitespace()).map(|column| line_start + column));
        line_start += line.len() + 1;
    }
    openings
}

enum Event {
    Function(usize),
    Branch,
    Opening,
    Closing,
}

fn events_in(dart: &DartCode) -> Vec<(usize, Event)> {
    let functions = dart.functions.iter().enumerate().map(|(position, function)| (function.body.start, Event::Function(position)));
    let branches = BRANCH.ranges_in(dart.code).into_iter().map(|branch| (branch.start, Event::Branch));
    let braces = dart.code.match_indices(['{', '}']).map(|(index, brace)| (index, if brace == "{" { Event::Opening } else { Event::Closing }));
    let mut events: Vec<(usize, Event)> = functions.chain(branches).chain(braces).collect();
    events.sort_by_key(|(offset, _)| *offset);
    events
}

impl Measures {
    fn enter_block(&mut self, open_depth: &mut usize) {
        *open_depth += 1;
        self.block_depth = self.block_depth.max(*open_depth);
    }

    pub fn of_functions(dart: &DartCode) -> Vec<Self> {
        let openings = line_openings(dart.code);
        let opened_before = |offset: usize| openings.partition_point(|opening| *opening < offset);
        let sizes = dart.functions.iter().map(|function| Self {
            line_count: 1 + opened_before(function.body.end).saturating_sub(opened_before(function.open_index + 1)),
            parameter_count: function.parameters.len(),
            complexity: 1,
            block_depth: 0,
        });
        let mut measures: Vec<Self> = sizes.collect();
        let mut open_functions: Vec<(usize, usize)> = Vec::new();
        let mut open_blocks: Vec<bool> = Vec::new();
        for (offset, event) in events_in(dart) {
            while open_functions.pop_if(|(position, _)| dart.functions[*position].body.end <= offset).is_some() {}
            let innermost = open_functions.last_mut();
            match event {
                Event::Function(position) => open_functions.push((position, 0)),
                Event::Branch => innermost.into_iter().for_each(|(position, _)| measures[*position].complexity += 1),
                Event::Opening => {
                    let is_control = dart.control_blocks.contains(&offset);
                    open_blocks.push(is_control);
                    innermost.into_iter().filter(|_| is_control).for_each(|(position, depth)| measures[*position].enter_block(depth));
                }
                Event::Closing => {
                    let was_control = open_blocks.pop().unwrap_or(false);
                    innermost.into_iter().filter(|_| was_control).for_each(|(_, depth)| *depth = depth.saturating_sub(1));
                }
            }
        }
        measures
    }
}
