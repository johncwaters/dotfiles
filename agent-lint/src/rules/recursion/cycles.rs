use crate::rule::Report;
use std::collections::{HashMap, HashSet};

pub struct Call<'source> {
    pub caller: usize,
    pub caller_name: &'source str,
    pub target: usize,
    pub target_name: &'source str,
}

fn neighbours(edges: impl Iterator<Item = (usize, usize)>) -> HashMap<usize, Vec<usize>> {
    let mut neighbours_by_function: HashMap<usize, Vec<usize>> = HashMap::new();
    for (from, to) in edges {
        neighbours_by_function.entry(from).or_default().push(to);
    }
    neighbours_by_function
}

fn finish_order(calls: &[Call]) -> Vec<usize> {
    let targets_by_caller = neighbours(calls.iter().map(|call| (call.caller, call.target)));
    let mut seen = HashSet::new();
    let mut finished = Vec::new();
    for start in calls.iter().map(|call| call.caller) {
        let mut waiting = vec![(start, false)];
        while let Some((function, is_finished)) = waiting.pop() {
            if is_finished {
                finished.push(function);
                continue;
            }
            if !seen.insert(function) {
                continue;
            }
            waiting.push((function, true));
            waiting.extend(targets_by_caller.get(&function).into_iter().flatten().map(|target| (*target, false)));
        }
    }
    finished
}

fn circle_by_function(calls: &[Call]) -> HashMap<usize, usize> {
    let callers_by_target = neighbours(calls.iter().map(|call| (call.target, call.caller)));
    let mut circle_by_function = HashMap::new();
    for root in finish_order(calls).into_iter().rev() {
        let mut waiting = vec![root];
        while let Some(function) = waiting.pop() {
            if circle_by_function.contains_key(&function) {
                continue;
            }
            circle_by_function.insert(function, root);
            waiting.extend(callers_by_target.get(&function).into_iter().flatten());
        }
    }
    circle_by_function
}

fn report_of(call: &Call) -> Report {
    let Call { caller_name, target_name, .. } = call;
    let is_direct = call.caller == call.target;
    let shown = if is_direct { format!("{caller_name} calls itself") } else { format!("{caller_name} calls {target_name}, which calls back into {caller_name}") };
    Report { count: 1, shown }
}

pub fn reports_of_cycles(calls: &[Call]) -> Vec<Report> {
    let circle_by_function = circle_by_function(calls);
    calls.iter().filter(|call| circle_by_function.get(&call.caller) == circle_by_function.get(&call.target)).map(report_of).collect()
}
